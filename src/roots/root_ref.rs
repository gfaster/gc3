//! Root references and projections
use std::{marker::PhantomData, ops::Deref};

use crate::{FromInCx, Pointer};

use super::{Root, RootMut, RootTypedMut};

/// Rooted reference to an object
pub struct Ref<'root, Ptr, T> {
    item: &'root T,
    _root: PhantomData<Root<'root, Ptr>>
}


impl<'root, Ptr> From<Root<'root, Ptr>> for Ref<'root, Ptr, Ptr> {
    fn from(value: Root<'root, Ptr>) -> Self {
        Ref { item: value.get_ptr(), _root: PhantomData }
    }
}

impl<'root, Ptr> From<RootMut<'root, Ptr>> for Ref<'root, Ptr, Ptr> {
    fn from(value: RootMut<'root, Ptr>) -> Self {
        value.into_root().into()
    }
}

impl<'a, Ptr> From<&'a RootMut<'_, Ptr>> for Ref<'a, Ptr, Ptr> {
    fn from(value: &'a RootMut<'_, Ptr>) -> Self {
        value.to_root().into()
    }
}

impl<'root, Ptr, T> From<RootTypedMut<'root, Ptr, T>> for Ref<'root, Ptr, Ptr> {
    fn from(value: RootTypedMut<'root, Ptr, T>) -> Self {
        value.into_untyped().into()
    }
}

impl<'a, Ptr: FromInCx<T>, T> From<&'a RootTypedMut<'_, Ptr, T>> for Ref<'a, Ptr, T> {
    fn from(value: &'a RootTypedMut<'_, Ptr, T>) -> Self {
        Ref { item: value, _root: PhantomData }
    }
}


impl<'root, Ptr, T> Ref<'root, Ptr, T> {
    pub fn into_inner(self) -> &'root T {
        self.item
    }
}

impl<'root, Ptr: Pointer> Ref<'root, Ptr, Ptr> {
    pub fn as_obj(self) -> Option<&'root Ptr::Obj> {
        self.item.get_obj().map(|x| unsafe { x.as_ref() })
    }
}

impl<'root, Ptr, T> Clone for Ref<'root, Ptr, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<'root, Ptr, T> Copy for Ref<'root, Ptr, T> { }

impl<'root, Ptr, T> Deref for Ref<'root, Ptr, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        self.item
    }
}

#[doc(hidden)]
#[must_use]
pub unsafe fn root_projection_helper<'root, Ptr, T, F>(_: &Ref<'root, Ptr, T>, field: &'root F) -> Ref<'root, Ptr, F> {
    Ref { item: field, _root: PhantomData }
}

#[macro_export]
macro_rules! rp {
    ($base:expr=>$field:ident) => {{
        let __root_ref: $crate::roots::root_ref::Ref<_, _> = $base.into();
        unsafe {$crate::roots::root_ref::root_projection_helper(
            &__root_ref,
            &$crate::roots::root_ref::Ref::into_inner(__root_ref).field
        )}
    }};
}

