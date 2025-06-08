//! Basic example implementation where it's all dyn 
//!
//! requires nightly Rust to avoid Crimes
#![feature(ptr_metadata)]

use std::{alloc::Layout, any::Any, ptr::{self, NonNull}};

use gc3::{root, roots::RootSentinel, set_root, trace::{Trace, Tracer}, Context, ContextExt, FromInCx, GcAllocator, Object, Pointer};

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
    meta: ptr::DynMetadata<dyn DynObj>,
    obj: T,
}


impl DynObjContainer<()> {
    unsafe fn instance(this: NonNull<Self>) -> NonNull<DynObjContainer<dyn DynObj>> {
        let meta = unsafe { (*this.as_ptr()).meta };
        NonNull::from_raw_parts(this, meta)
    }
}

#[diagnostic::do_not_recommend]
unsafe impl Trace<DynPtr> for DynObjContainer<dyn DynObj> {
    fn trace(&self, tr: &mut Tracer<DynPtr>) {
        self.obj.trace(tr)
    }
}

unsafe impl Object<DynPtr> for DynObjContainer<dyn DynObj> {
    unsafe fn fatten<'a>(this: NonNull<()>) -> NonNull<Self> {
        unsafe { DynObjContainer::instance(this.cast()) }
    }
}

unsafe impl Trace<DynPtr> for DynPtr {
    fn trace(&self, tr: &mut Tracer<DynPtr>) {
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
}

unsafe impl<T: DynObj> FromInCx<T> for DynPtr {
    fn from_cx_unguarded<Cx: Context<Ptr = Self>>(cx: &Cx, val: T) -> Self {
        let obj = DynObjContainer {
            meta: ptr::metadata::<dyn DynObj>(&val),
            obj: val,
        };
        let backing = unsafe { cx.allocator().alloc(Layout::new::<DynObjContainer<T>>()).cast::<DynObjContainer<T>>() };
        unsafe { backing.write(obj); }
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
    let cx = DynContext {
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
        fn trace(&self, _tr: &mut Tracer<DynPtr>) { }
    }


    {
        root!(cx => r1, r2, d1);
        set_root!(cx => d1 = NoisyDrop("d1"));
        {
            // this root will be dropped sooner
            root!(cx => _d2);
            set_root!(cx => _d2 = NoisyDrop("d2"));

            set_root!(cx => r1 = 10);
            set_root!(cx => r2 = true);

            assert_eq!(*r1, 10);
            assert_eq!(*r2, true);
            unsafe { cx.collect() };
        }
        println!("alive: {}", d1.0);
    }
    unsafe { cx.collect() };

    {
        root!(cx => v, r2, r3, r4, r5, r6);
    }


}
