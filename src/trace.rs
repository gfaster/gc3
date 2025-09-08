use std::{marker::PhantomData, ptr::NonNull};

pub struct Tracer<Ptr> {
    // TODO: this is a Vec, which is not great for obvious reasons. I had an idea of changing
    // around the traversal pointers in the allocator to implicit marked and unmarked linked lists.
    // To facilitate that, I could make Tracer a trait and associated type on the GcAllocator. That
    // could defer to a simple implementation as a "default".
    pub(crate) buffer: Vec<TraceRes<Ptr>>,
}

impl<Ptr> Tracer<Ptr> {
    /// register a single pointer to trace
    ///
    /// # Safety
    ///
    /// `ptr` must be valid
    pub unsafe fn push_single(&mut self, ptr: Ptr) {
        unsafe { self.push(TraceRes::single(ptr)) };
    }

    /// Register trace results. If you're only adding a single pointer, prefer
    /// [`Tracer::push_single`]
    ///
    /// # Safety
    ///
    /// All pointer refered to by `res` must be valid
    pub unsafe fn push(&mut self, res: TraceRes<Ptr>) {
        // don't bother saving nop traces
        if let TraceResInner::Struct(_, 0) = res.inner {
            return
        }
        self.buffer.push(res);
    }
}

#[derive(Clone, Copy)]
pub(crate) enum TraceResInner<Ptr> {
    /// offsets of `Ptr` occurances in the object. Each bit represents a `Ptr` at the corresponding
    /// offset (stride is `alignof Ptr`).
    Struct(NonNull<Ptr>, u64),

    Single(Ptr),

    // Other(NonNull<dyn Trace<Ptr>>),

    /// tracing is incomplete (e.g. there's a mutably borrowed `RefCell`)
    Abort,
}

#[derive(Clone, Copy, Debug)]
pub struct OffsetPack<T, Ptr> {
    _phantom: PhantomData<(T, Ptr)>,
    bits: u64,
}

impl<T, Ptr> OffsetPack<T, Ptr> {
    pub const fn new(offsets: &[usize]) -> Self {
        let mut bits: u64 = 0;
        let mut i = 0;
        while i < offsets.len() {
            let offset = offsets[i];
            debug_assert!(offset.trailing_zeros() >= align_of::<Ptr>().trailing_zeros());
            debug_assert!(offset < size_of::<T>());

            debug_assert!(offset.is_multiple_of(size_of::<Ptr>()));

            let offset = offset / size_of::<Ptr>();

            if offset >= (u64::BITS as usize) {
                panic!("TODO: handle large offsets")
            }
            bits |= 1 << offset;
            i += 1;
        }
        OffsetPack { 
            _phantom: PhantomData,
            bits
        }
    }
}


#[derive(Clone, Copy)]
pub struct TraceRes<Ptr> {
    pub(crate) inner: TraceResInner<Ptr>,
}

impl<Ptr> TraceRes<Ptr> {
    /// Create a `TraceRes` from field offsets
    ///
    /// # Safety
    ///
    /// offsets used to construct `pack` must be precise valid
    pub unsafe fn from_pack<T>(item: &T, pack: OffsetPack<T, Ptr>) -> Self {
        assert!(align_of::<T>() >= align_of::<Ptr>());
        Self {
            inner: TraceResInner::Struct(NonNull::from(item).cast(), pack.bits),
        }
    }

    /// Construct using a slice of offsets from a pointer. Panics if any `offsets[i] >= 64`.
    /// Duplicates are ignored.
    ///
    /// # Safety
    ///
    /// - must be valid: `forall i < offsets.len(), *start.cast::<Ptr>().byte_add(offsets[i])` 
    /// - must be true `forall i < offsets.len(), offsets[i].trailing_zeros() >=
    ///   align_of::<Ptr>().trailing_zeros()`
    /// - Note this means the offsets must belong to the same allocation as start
    /// - Note: we use `byte_add` to allow building using [`std::mem::offset_of!`]
    pub unsafe fn at_offsets(start: NonNull<()>, offsets: &[usize]) -> Self {
        // I was considering using an optimization with Self::single() which would be more
        // cache-friendly, but that requires Ptr: Clone and I haven't thought about the semantics
        // of that for cases where Ptr has additional advanced semantics such as refcounting for
        // mutability optimizations or an implicit Pin for compacting.
        let mut offs: u64 = 0;
        for &offset in offsets {
            if cfg!(miri) {
                // do a dereference to catch out-of-bounds bugs earlier. If this fails here - it
                // *will* fail later, but at least here it will fail with the culprit in the
                // backtrace
                let _ = unsafe { &*start.cast::<Ptr>().byte_add(offset).as_ptr() };
            } else {
                // this assert is redundent under miri, but I want to keep it for normal debug
                debug_assert!(offset.is_multiple_of(align_of::<Ptr>()));
                debug_assert!(offset.is_multiple_of(size_of::<Ptr>()));
            }
            let offset = offset >> size_of::<Ptr>().trailing_zeros();
            if offset >= (u64::BITS as usize) {
                todo!("handle offset of {offset} (larger than {})", u64::BITS)
            }
            offs |= 1 << offset;
        }
        Self {
            inner: TraceResInner::Struct(start.cast(), offs),
        }
    }

    pub const fn single(p: Ptr) -> Self {
        Self {
            inner: TraceResInner::Single(p)
        }
    }

    /// tracing cannot be completed (e.g. there's a mutably borrowed `RefCell`)
    pub const fn abort() -> Self {
        Self {
            inner: TraceResInner::Abort
        }
    }
}


/// Tracing is how we discover pointers to the heap. 
///
/// You should implement `Trace` on anything that may contain pointers, though note that *only*
/// the corresponding `Obj` may be managed by the GC. If you want to manage abritrary types, that
/// functionality must be builtin to Obj.
///
/// The advantage of forcing managed memory to be through `Obj` is that implementations that have a
/// single `Obj` or that utilize `dyn` don't need their allocators to store the `Layout` in the
/// allocation.
///
/// This is also why we separate `Trace` from [`Object`][crate::Object]. This has the added
/// advantage of letting `Trace` be implemented for arbitrary containers and even references, while
/// continuing to allow `drop` implementations to run (with some degree of safety -- we still need
/// to block creating roots during gc)
///
/// It is safe to implement `Trace<Ptr> for Ptr`. It should just add itself to `tr`
///
/// # Safety
///
/// [`Trace::trace`] Must be precise and complete, though it may add `Ptr`s where
/// [`Pointer::get_obj`] returns `None`
///
/// [`Pointer::get_obj`]: `crate::Pointer::get_obj`
pub unsafe trait Trace<Ptr> {
    /// find all the contained `Ptr`s in `Self`.
    ///
    /// # Safety
    ///
    /// Must not be called, directly or indirectly, in `drop`
    unsafe fn trace(&self, tr: &mut Tracer<Ptr>);
}
