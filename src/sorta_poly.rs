use std::ptr::NonNull;

use crate::{Context, Pointer};

pub unsafe trait FromInCx<T>: Pointer {
    fn from_cx_unguarded<Cx: Context<Ptr = Self>>(cx: &mut Cx, val: T) -> Self;

    unsafe fn get_from_ptr(p: &Self) -> Option<&T>;

    unsafe fn get_from_ptr_unchecked(p: &Self) -> &T {
        unsafe { Self::get_from_ptr(p).unwrap_unchecked() }
    }
}


/// sum type variant
///
/// This is a little bit awkward to use because of the Orphan Rule. I recommend making a
/// `repr(transparent)` wrapper and implementing `Deref` and `From`
pub unsafe trait SumVariant<Base> {
    unsafe fn make_unguarded<Cx: Context>(cx: &Cx, val: Self) -> Base where Self: Sized;

    /// get a pointer to self from a base pointer, if the variant matches.
    ///
    /// This function initially took `NonNull<Base>` since I was thinking it went to the heap
    /// allocation, but I've changed it to go to the Ptr instead
    ///
    /// ## Safety
    /// Since Base is considered a raw pointer, it must be valid
    unsafe fn from_base(p: &Base) -> Option<&Self>;

    unsafe fn from_base_unchecked(p: &Base) -> &Self {
        unsafe { Self::from_base(p).unwrap_unchecked() }
    }

    /// get a pointer to self from a base pointer, if the variant matches. Note this cannot be
    /// implemented in terms of `from_base` since we must be able to mutate through the pointer
    ///
    /// This is necessary for initialization of values
    ///
    /// ## Safety
    /// Since Base is considered a raw pointer, it must be valid
    unsafe fn from_base_raw(p: NonNull<Base>) -> Option<NonNull<Self>>;

    unsafe fn from_base_raw_unchecked(p: NonNull<Base>) -> NonNull<Self> {
        unsafe { Self::from_base_raw(p).unwrap_unchecked() }
    }
}
