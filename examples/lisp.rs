use std::{alloc::Layout, cell::Cell, mem::offset_of, ptr::NonNull};

use gc3::{root, roots::{RootClone, RootSentinel}, root_alloc, trace::{OffsetPack, Trace, TraceRes, Tracer}, Context, ContextExt, FromInCx, GcAllocator, Object, Pointer};

#[allow(unused_imports)]
use gc3::roots as _;

const _: () = assert!(usize::BITS == 64);

const PTR_MASK: usize = 0x_FFFF_FFFF_FFFF_FFF8;
const NUM_MASK: usize = 0x_0000_0000_0000_0001;

impl From<i32> for Lp {
    fn from(value: i32) -> Self {
        let val_usize = (value as u32 as usize) << 1;
        debug_assert_eq!(val_usize.count_ones(), value.count_ones());
        debug_assert_eq!(val_usize & NUM_MASK, 0);
        Lp { inner: std::ptr::without_provenance_mut(val_usize | NUM_MASK) }
    }
}

pub enum LpKind {
    Nil,
    Num(i32),
    Pair(NonNull<Pair>),
}

/// lisp object pointer
#[derive(Debug, Clone, Copy)]
pub struct Lp {
    inner: *mut Pair
}

impl Lp {
    fn nil() -> Self {
        Lp { inner: std::ptr::null_mut() }
    }

    fn is_nil(self) -> bool {
        self.inner.is_null()
    }

    fn kind(self) -> LpKind {
        let addr = self.inner.addr();
        if addr & !PTR_MASK == 0 {
            NonNull::new(self.inner).map_or(LpKind::Nil, LpKind::Pair)
        } else if addr & NUM_MASK == 1 {
            LpKind::Num((addr >> 1) as i32)
        } else {
            panic!("invalid LP")
        }
    }
}

unsafe impl Pointer for Lp {
    type Obj = Pair;

    fn get_obj(&self) -> Option<NonNull<Self::Obj>> {
        if self.inner.addr() & !PTR_MASK == 0 {
            NonNull::new(self.inner)
        } else {
            None
        }
    }

    unsafe fn trace_object(&self, tr: &mut gc3::trace::Tracer<Self>) {
        unsafe { self.get_obj().unwrap_unchecked().as_ref().trace(tr) }
    }
}

unsafe impl Object<Lp> for Pair {
    unsafe fn fatten<'a>(this: NonNull<()>) -> NonNull<Self> {
        this.cast()
    }
}

unsafe impl Trace<Lp> for Pair {
    unsafe fn trace(&self, tr: &mut Tracer<Lp>) {
        const OFFS: OffsetPack<Pair, Lp> = OffsetPack::new(&[
            offset_of!(Pair, car),
            offset_of!(Pair, cdr),
        ]);

        unsafe { 
            tr.push(TraceRes::from_pack(self, OFFS))
        };
    }
}

type LpRoot<'a> = gc3::roots::Root<'a, Lp>;

/// Pair/cons cell
pub struct Pair {
    car: Cell<Lp>,
    cdr: Cell<Lp>,
}

unsafe impl FromInCx<Pair> for Lp {
    fn from_cx_unguarded<Cx: Context<Ptr = Self>>(cx: &mut Cx, val: Pair) -> Self {
        let p = unsafe { cx.allocator().alloc(Layout::for_value(&val)).cast::<Pair>() };
        unsafe { p.write(val) };
        Lp { inner: p.as_ptr() }
    }

    unsafe fn get_from_ptr(p: &Self) -> Option<&Pair> {
        p.get_obj().map(|p| unsafe { p.as_ref() })
    }
}


impl Pair {
    /// (nil . nil)
    fn nil_cons() -> Self {
        Pair { car: Cell::new(Lp::nil()), cdr: Cell::new(Lp::nil()) }
    }
}

pub struct LispContext {
    root: RootSentinel<Lp>,
    alloc: gc3::alloc::StdAllocator,
}

unsafe impl Context for LispContext {
    type Ptr = Lp;

    type Obj = Pair;

    type Alloc = gc3::alloc::StdAllocator;

    fn root_base(&self) -> &gc3::roots::RootSentinel<Self::Ptr> {
        &self.root
    }

    fn allocator(&self) -> &Self::Alloc {
        &self.alloc
    }
}

fn display(cx: &LispContext, list: LpRoot) {
    if list.get_ptr().is_nil() {
        print!("nil");
        return;
    }
    root!(*cx => p, head);
    let mut p = p.set_from(list);
    let mut head = head.set_from(list);
    if let Some(pair) = head.to_root().get_variant::<Pair>() {
        print!("(");
        unsafe { p.set(pair.car.get()) };
        display(cx, p.to_root());
        unsafe { head.set(pair.cdr.get()); }
    } else {
        match head.get_ptr().kind() {
            LpKind::Num(i) => print!("{i}"),
            LpKind::Nil | LpKind::Pair(_) => unreachable!(),
        }
        return
    }
    loop {
        if head.get_ptr().is_nil() {
            print!(")");
            return
        }
        if let Some(pair) = head.to_root().get_variant::<Pair>() {
            print!(" ");
            unsafe { p.set(pair.car.get()) };
            display(cx, p.to_root());

            unsafe { head.set(pair.cdr.get()) };
        } else {
            print!(" . ");
            match head.get_ptr().kind() {
                LpKind::Num(i) => print!("{i})"),
                LpKind::Nil | LpKind::Pair(_) => unreachable!(),
            }
            return
        }
    }
}

fn main() {
    let mut cx = LispContext {
        root: unsafe { RootSentinel::new() },
        alloc: gc3::alloc::StdAllocator::new(),
    };

    {
        root!(cx => list, head, next);
        root_alloc!(cx => next = Pair::nil_cons());
        let list = list.root_clone_from(&next);
        let mut head = head.root_clone_from(&next);

        for i in 0..5 {
            root!(cx => next);
            root_alloc!(cx => next = Pair::nil_cons());
            head.car.set(i.into());
            head.cdr.set(*next.as_untyped().get_ptr());
            head = head.root_clone_from(&next);
            cx.collect();
        }

        head.car.set(Lp::from(100));

        // do it over!
        for _ in 0..100 {
            head = head.root_clone_from(&list);
            for i in 5..10 {
                root!(cx => next);
                root_alloc!(cx => next = Pair::nil_cons());
                head.car.set(i.into());
                head.cdr.set(*next.as_untyped().get_ptr());
                head = head.root_clone_from(&next);
            }
        }

        cx.collect();

        display(&cx, *list.as_untyped());
        println!();
    }

    cx.collect();
}
