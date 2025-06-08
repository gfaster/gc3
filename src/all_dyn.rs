//! Basic example implementation where it's all dyn

use std::{any::Any, ptr::NonNull};

use crate::{root::RootSentinel, Context, GcAllocator, Object, Pointer, SumVariant};

pub struct DynContext {
    root: RootSentinel<DynPtr>,
    alloc: crate::alloc::StdAllocator,
}

unsafe impl Context for DynContext {
    type Ptr = DynPtr;

    type Obj = dyn DynObj;

    type Alloc = crate::alloc::StdAllocator;

    fn root_base(&self) -> &crate::root::RootSentinel<Self::Ptr> {
        &self.root
    }

    fn allocator(&self) -> &Self::Alloc {
        &self.alloc
    }
}

pub trait DynObj: Any + Object {}
impl<T: Any + Object + ?Sized> DynObj for T {}

pub struct DynPtr {
    inner: NonNull<dyn DynObj>
}

unsafe impl Pointer for DynPtr {
    type Obj = dyn DynObj;

    fn get_obj(&self) -> Option<NonNull<Self::Obj>> {
        Some(self.inner)
    }
}

unsafe impl<T: Any + Object> SumVariant<DynPtr> for T {
    unsafe fn make_unguarded<Cx: Context>(cx: &Cx, val: Self) -> DynPtr where Self: Sized {
        let backing = unsafe { cx.allocator().alloc(std::alloc::Layout::new::<Self>()).cast::<Self>() };
        unsafe { backing.write(val); }
        DynPtr {
            inner: backing,
        }
    }

    unsafe fn from_base(p: &DynPtr) -> Option<&Self> {
        let r = unsafe { p.inner.as_ref() };
        <dyn Any>::downcast_ref(r)
    }

    unsafe fn from_base_raw(p: NonNull<DynPtr>) -> Option<NonNull<Self>> {
        unsafe { Self::from_base(p.as_ref()).map(NonNull::from) }
    }
}
