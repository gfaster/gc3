//! gc allocator that uses `std`

use std::{alloc::{handle_alloc_error, Layout, LayoutError}, cell::Cell, mem::offset_of, ptr::NonNull};

use crate::raw_box::RawBox;

use super::GcAllocator;

mod bits {
    pub type Flags = u16;
    pub const MARKED: Flags = 1 << 0;
    pub const HIGH_ALIGN: Flags = 1 << 1;
}

#[repr(C)]
#[derive(Debug)]
pub(crate) struct Allocation {
    next: Cell<NonNull<Allocation>>,
    prev: Cell<NonNull<Allocation>>,
    flags: Cell<bits::Flags>,
    /// if the allocation is a high alignment, (marked by [`bits::HIGH_ALIGN`]), then this field
    /// contains the offset of the actual allocation.
    obj: usize,
    obj_if_large: (),
}

const _: () = assert!(align_of::<Allocation>() == align_of::<usize>());

impl Allocation {
    const fn layout_with_obj(layout: Layout) -> Result<(Layout, usize), LayoutError> {
        let base = if layout.align() <= align_of::<usize>() {
            unsafe { Layout::from_size_align_unchecked(offset_of!(Allocation, obj), align_of::<Allocation>()) }
        } else {
            unsafe { Layout::from_size_align_unchecked(offset_of!(Allocation, obj_if_large), align_of::<Allocation>()) }
        };
        let (k, obj_off) = match base.extend(layout) {
            Ok(x) => x,
            e @ Err(_) => return e,
        };
        let k = k.pad_to_align();
        Ok((k, obj_off))
    }
}

pub unsafe fn alloc(root: &Allocation, layout: Layout) -> NonNull<u8> {
    let is_high_align = align_of::<usize>() < layout.align();
    let (layout, off) = Allocation::layout_with_obj(layout).unwrap();
    let p = unsafe { std::alloc::alloc(layout) };
    if p.is_null() {
        handle_alloc_error(layout)
    }
    let header = p.cast::<Allocation>();
    // We always set offset in the obj field for efficiency. It will likely just be overwritten
    // if it isn't a large align allocation. I might want to consider using a MaybeUninit to help
    // catch bugs under Miri.
    unsafe { header.write(Allocation {
        next: Cell::new(NonNull::dangling()),
        prev: Cell::new(NonNull::dangling()),
        flags: Cell::new(if is_high_align { bits::HIGH_ALIGN } else { 0 }),
        obj: off,
        obj_if_large: ()
    }) };

    let next = root.next.get();
    let prev = NonNull::from(root);
    unsafe {next.as_ref().prev.set(NonNull::new_unchecked(header))}
    unsafe { (*header).next.set(next) };
    unsafe { (*header).prev.set(prev) };
    root.next.set(unsafe { NonNull::new_unchecked(header) });

    unsafe { NonNull::new_unchecked(p.byte_add(off)) }
}

pub unsafe fn free(alloc: NonNull<u8>, layout: Layout) {
    let (layout, off) = Allocation::layout_with_obj(layout).unwrap();
    let alloc = unsafe { alloc.byte_sub(off).cast::<Allocation>() };
    let header = unsafe { alloc.as_ref() };
    // get both next pointer and next ref to avoid stacked borrows issues
    let next = header.next.get();
    let next_ref = unsafe { header.next.get().as_ref() };
    let prev = header.prev.get();
    let prev_ref = unsafe { header.prev.get().as_ref() };
    next_ref.prev.set(prev);
    prev_ref.next.set(next);
    unsafe { std::alloc::dealloc(alloc.cast().as_ptr(), layout); }
}

pub unsafe fn set_mark(alloc: NonNull<u8>, layout: Layout, mark: bool) {
    let (_layout, off) = Allocation::layout_with_obj(layout).unwrap();
    let alloc = unsafe { alloc.byte_sub(off).cast::<Allocation>() };
    let header = unsafe { alloc.as_ref() };
    let mut f = header.flags.get();
    f &= !bits::MARKED;
    f |= (mark as bits::Flags) * bits::MARKED;
    header.flags.set(f);
}

pub unsafe fn get_mark(alloc: NonNull<u8>, layout: Layout) -> bool {
    let (_layout, off) = Allocation::layout_with_obj(layout).unwrap();
    let alloc = unsafe { alloc.byte_sub(off).cast::<Allocation>() };
    let header = unsafe { alloc.as_ref() };
    let f = header.flags.get();
    f & bits::MARKED == bits::MARKED
}


pub struct StdAllocator {
    pressure: Cell<u8>,
    sentinel: RawBox<Allocation>,
}

impl StdAllocator {
    pub fn new() -> Self {
        let sentinel = RawBox::new(Allocation {
            next: Cell::new(NonNull::dangling()),
            prev: Cell::new(NonNull::dangling()),
            flags: Cell::new(0),
            // shift to maximize chances of accidental deref crashing (so it's not subtracting 1)
            obj: usize::MAX >> 1,
            obj_if_large: (),
        });
        sentinel.next.set(NonNull::from(&*sentinel));
        sentinel.prev.set(NonNull::from(&*sentinel));
        Self {
            pressure: Cell::new(0),
            sentinel,
        }
    }
}

impl Default for StdAllocator {
    fn default() -> Self {
        Self::new()
    }
}

/// this is completely arbitrary
fn pressure_of(layout: Layout) -> u8 {
    (layout.size() / 1024).clamp(1, u8::MAX as usize) as u8
}

unsafe impl GcAllocator for StdAllocator {
    unsafe fn alloc(&self, layout: Layout) -> NonNull<u8> {
        self.pressure.update(|p| p.saturating_add(pressure_of(layout)));
        unsafe { alloc(&self.sentinel, layout) }
    }

    unsafe fn free(&self, alloc: NonNull<u8>, layout: Layout) {
        self.pressure.update(|p| p.saturating_sub(pressure_of(layout)));
        unsafe { free(alloc, layout) }
    }

    unsafe fn set_mark(alloc: NonNull<u8>, layout: Layout, mark: bool) {
        unsafe { set_mark(alloc, layout, mark); }
    }

    unsafe fn get_mark(alloc: NonNull<u8>, layout: Layout) -> bool {
        unsafe { get_mark(alloc, layout) }
    }

    fn pressure(&self) -> u8 {
        self.pressure.get()
    }

    fn doing_collection(&self) {
        self.pressure.update(|p| p / 2);
    }

    unsafe fn iterate_allocations(&self) -> impl Iterator<Item = NonNull<usize>> {
        let end = NonNull::from(&*self.sentinel);
        let mut it = unsafe { (*end.as_ptr()).next.get() };
        std::iter::from_fn(move || {
            if it == end {
                return None
            }
            let p = it.as_ptr();
            let is_high_align = unsafe { (*p).flags.get() & bits::HIGH_ALIGN == bits::HIGH_ALIGN };

            let off = if is_high_align {
                // if it's a high-align, we store the offset from the start in .obj
                unsafe { (*p).obj }
            } else {
                offset_of!(Allocation, obj)
            };
            let obj = unsafe { it.byte_add(off).cast::<usize>() };
            it = unsafe {(*it.as_ptr()).next.get()};
            Some(obj)
        })
    }
}
