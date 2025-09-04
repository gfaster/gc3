use std::{alloc::Layout, ptr::NonNull};

pub mod roots;
pub mod alloc;
pub mod trace;
pub mod collect;
mod trace_impls;
mod raw_box;

mod sorta_poly;
pub use alloc::GcAllocator;
pub use sorta_poly::*;


pub unsafe trait Context {
    type Ptr: Pointer;
    type Obj: Object<Self::Ptr> + ?Sized;
    type Alloc: GcAllocator;

    fn root_base(&self) -> &roots::RootSentinel<Self::Ptr>;
    fn allocator(&self) -> &Self::Alloc;
}

pub trait ContextExt: Context + Sized {
    unsafe fn collect(&mut self) {
        unsafe { collect::collect(self) };
    }
}

impl<T: Context> ContextExt for T { }


pub unsafe trait Object<Ptr>: trace::Trace<Ptr> {
    /// get a fat pointer from a thin pointer. If `Self: Sized`, this can be implemented as just a
    /// cast.
    unsafe fn fatten<'a>(this: NonNull<()>) -> NonNull<Self>;

    /// if `Self` is unsized in a way that is unrepresentable normally, this function can be used
    /// to return the actual layout
    fn actual_layout(&self) -> Layout {
        Layout::for_value(self)
    }
}

pub unsafe trait Pointer: Sized {
    type Obj: Object<Self> + ?Sized;

    /// get a pointer to the object, if it lives on the heap. This returns an option so that we can
    /// store values inline.
    fn get_obj(&self) -> Option<NonNull<Self::Obj>>;
}
