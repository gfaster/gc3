//! Basic example implementation where it's all dyn 

use std::{alloc::Layout, any::Any, mem::MaybeUninit, ptr::NonNull};

use gc3::{root, roots::RootSentinel, root_alloc, trace::{Trace, Tracer}, Context, ContextExt, FromInCx, GcAllocator, Object, Pointer};

#[allow(unused_imports)]
use gc3::roots as _;

pub struct DynContext {
    root: RootSentinel<DynPtr>,
    alloc: gc3::alloc::StdAllocator,
}

unsafe impl Context for DynContext {
    type Ptr = DynPtr;

    type Obj = DynObjContainer<dyn DynObj>;

    type Alloc = gc3::alloc::StdAllocator;

    fn root_base(&self) -> &gc3::roots::RootSentinel<Self::Ptr> {
        &self.root
    }

    fn allocator(&self) -> &Self::Alloc {
        &self.alloc
    }
}

pub trait DynObj: Any + Trace<DynPtr> {}
impl<T: Any + Trace<DynPtr> + ?Sized> DynObj for T {}

/// I was unclear about it, but it seems like the coersion here is [sound].
///
/// [sound]: https://doc.rust-lang.org/reference/type-coercions.html#r-coerce.unsized.composite
#[repr(C)]
pub struct DynObjContainer<T: ?Sized> {
    /// points to self. This is a workaround for pointer metadata
    ///
    /// Must always be init after construction.
    ptr: MaybeUninit<NonNull<DynObjContainer<dyn DynObj>>>,
    obj: T
}


impl DynObjContainer<()> {
    unsafe fn instance(this: NonNull<Self>) -> NonNull<DynObjContainer<dyn DynObj>> {
        unsafe { (*this.as_ptr()).ptr.assume_init_read() }
    }
}

#[diagnostic::do_not_recommend]
unsafe impl Trace<DynPtr> for DynObjContainer<dyn DynObj> {
    unsafe fn trace(&self, tr: &mut Tracer<DynPtr>) {
        unsafe { self.obj.trace(tr) }
    }


}

unsafe impl Object<DynPtr> for DynObjContainer<dyn DynObj> {
    unsafe fn fatten<'a>(this: NonNull<()>) -> NonNull<Self> {
        unsafe { DynObjContainer::instance(this.cast()) }
    }
}

unsafe impl Trace<DynPtr> for DynPtr {
    unsafe fn trace(&self, tr: &mut Tracer<DynPtr>) {
        unsafe { tr.push_single(*self) };
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DynPtr {
    inner: NonNull<DynObjContainer<dyn DynObj>>
}

unsafe impl Pointer for DynPtr {
    type Obj = DynObjContainer<dyn DynObj>;

    fn get_obj(&self) -> Option<NonNull<Self::Obj>> {
        Some(self.inner)
    }

    unsafe fn trace_object(&self, tr: &mut gc3::trace::Tracer<Self>) {
        unsafe { self.get_obj().unwrap_unchecked().as_ref().trace(tr) }
    }
}

unsafe impl<T: DynObj> FromInCx<T> for DynPtr {
    fn from_cx_unguarded<Cx: Context<Ptr = Self>>(cx: &mut Cx, val: T) -> Self {
        let obj = DynObjContainer {
            ptr: MaybeUninit::uninit(),
            obj: val,
        };
        let backing = unsafe { cx.allocator().alloc(Layout::new::<DynObjContainer<T>>()).cast::<DynObjContainer<T>>() };
        unsafe { backing.write(obj); }
        let p: NonNull<DynObjContainer<dyn DynObj>> = backing;
        // explicitly use MaybeUninit::write to avoid accidentally doing a pointer write
        unsafe { MaybeUninit::write(&mut (*p.as_ptr()).ptr, p); }
        DynPtr {
            inner: backing,
        }
    }

    unsafe fn get_from_ptr(p: &Self) -> Option<&T> {
        let r = unsafe { p.inner.as_ref() };
        <dyn Any>::downcast_ref(&r.obj)
    }
}


fn main() {
    let mut cx = DynContext {
        root: unsafe { RootSentinel::new() },
        alloc: gc3::alloc::StdAllocator::new(),
    };

    struct NoisyDrop(&'static str);
    impl Drop for NoisyDrop {
        fn drop(&mut self) {
            println!("dropped: {}", self.0)
        }
    }
    unsafe impl Trace<DynPtr> for NoisyDrop {
        unsafe fn trace(&self, _tr: &mut Tracer<DynPtr>) { }
    }


    {
        root!(cx => r1, r2, d1);
        root_alloc!(cx => d1 = NoisyDrop("d1"));
        {
            // this root will be dropped sooner
            root!(cx => d2);
            root_alloc!(cx => d2 = NoisyDrop("d2"));

            root_alloc!(cx => r1 = 10);
            root_alloc!(cx => r2 = true);

            assert_eq!(*r1, 10);
            assert_eq!(*r2, true);
            drop(d2);
            println!("dropped root of d2");
            cx.collect();
        }
        println!("alive: {}", d1.0);
    }
    cx.collect();

    {
        root!(cx => v);
        root_alloc!(cx => v = NoisyDrop("v1"));
        root_alloc!(cx => v = true);
        root_alloc!(cx => v = NoisyDrop("v2"));
        root_alloc!(cx => v = true);
        root_alloc!(cx => v = NoisyDrop("v3"));
        root_alloc!(cx => v = true);
        let _ = *v;
    }
    cx.collect();


}
