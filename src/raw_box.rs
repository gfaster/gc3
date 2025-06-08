//! Sometimes you need a `Box` without that pesky uniqueness requirement

use std::{ops::{Deref, DerefMut}, ptr::NonNull};


#[repr(transparent)]
pub struct RawBox<T: ?Sized>(NonNull<T>);

impl<T> RawBox<T> {
    #[inline(always)]
    pub fn new(val: T) -> Self {
        RawBox(NonNull::from(Box::leak(Box::new(val))))
    }
}

impl<T: ?Sized> Drop for RawBox<T> {
    fn drop(&mut self) {
        let _ = unsafe { Box::from_raw(self.0.as_ptr()) };
    }
}

impl<T: ?Sized> Deref for RawBox<T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        unsafe { self.0.as_ref() }
    }
}

impl<T: ?Sized> DerefMut for RawBox<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        unsafe { self.0.as_mut() }
    }
}
