#![deny(clippy::transmute_undefined_repr)]

use crate::FromInCx;

use super::{Root, RootMut, RootTypedMut, UnsetRoot};

/// marker trait to allow writing a typed `Ptr` to get the equivalent typed root
///
/// # Safety
///
/// must be correct
pub unsafe trait RootOverwrite<'slot, Ptr> {
    type Out<T: 'slot>;

    /// Overwrite `self` with `ptr`, returning a new typed root
    ///
    /// # Safety
    ///
    /// `ptr` must be valid
    unsafe fn overwrite_root<T>(self, ptr: Ptr) -> Self::Out<T> where Ptr: FromInCx::<T>;
}

unsafe impl<'slot, Prev, Ptr> RootOverwrite<'slot, Ptr> for RootTypedMut<'slot, Ptr, Prev> {
    type Out<T: 'slot> = RootTypedMut<'slot, Ptr, T>;

    unsafe fn overwrite_root<T>(mut self, ptr: Ptr) -> Self::Out<T> {
        let _ = unsafe { self.root.as_mut().map_unchecked_mut(|p| p.p.write(ptr)) };
        unsafe { std::mem::transmute(self) }
    }
}

unsafe impl<'slot, Ptr> RootOverwrite<'slot, Ptr> for RootMut<'slot, Ptr> {
    type Out<T: 'slot> = RootTypedMut<'slot, Ptr, T>;

    unsafe fn overwrite_root<T>(mut self, ptr: Ptr) -> Self::Out<T> 
    where Ptr: FromInCx<T>
    {
        unsafe { self.set(ptr) };
        unsafe { self.into_typed() }
    }
}

unsafe impl<'slot, Ptr> RootOverwrite<'slot, Ptr> for UnsetRoot<'slot, Ptr> {
    type Out<T: 'slot> = RootTypedMut<'slot, Ptr, T>;

    unsafe fn overwrite_root<T>(self, ptr: Ptr) -> Self::Out<T> {
        let inner = unsafe { self.set(ptr) };
        unsafe { std::mem::transmute(inner) }
    }
}

/// Clone a pointer from another root
///
/// # Safety
///
/// Must maintain [`Root`] (or related) invariants
pub unsafe trait RootClone<'slot, Ptr, Other> {
    type Out: 'slot;
    fn root_clone_from(self, other: Other) -> Self::Out;
}

unsafe impl<'slot, Ptr: Clone> RootClone<'slot, Ptr, Root<'_, Ptr>> for RootMut<'slot, Ptr> {
    type Out = RootMut<'slot, Ptr>;

    fn root_clone_from(mut self, other: Root<'_, Ptr>) -> Self::Out {
        unsafe { self.set(other.ptr().clone()) };
        self
    }
}

unsafe impl<'slot, Ptr: Clone> RootClone<'slot, Ptr, RootMut<'_, Ptr>> for RootMut<'slot, Ptr> {
    type Out = RootMut<'slot, Ptr>;

    fn root_clone_from(mut self, other: RootMut<'_, Ptr>) -> Self::Out {
        unsafe { self.set(other.ptr().clone()) };
        self
    }
}

unsafe impl<'slot, Ptr: Clone + FromInCx<T>, T: 'slot> RootClone<'slot, Ptr, RootTypedMut<'_, Ptr, T>>
    for RootMut<'slot, Ptr>
{
    type Out = RootTypedMut<'slot, Ptr, T>;

    fn root_clone_from(self, other: RootTypedMut<'_, Ptr, T>) -> Self::Out {
        unsafe { self.overwrite_root(other.as_untyped().ptr().clone()) }
    }
}

unsafe impl<'slot, Ptr: Clone + FromInCx<T>, T: 'slot, Prev> RootClone<'slot, Ptr, &RootTypedMut<'_, Ptr, T>>
    for RootTypedMut<'slot, Ptr, Prev>
{
    type Out = RootTypedMut<'slot, Ptr, T>;

    fn root_clone_from(self, other: &RootTypedMut<'_, Ptr, T>) -> Self::Out {
        unsafe { self.overwrite_root(other.as_untyped().ptr().clone()) }
    }
}

unsafe impl<'slot, Ptr: Clone, Prev> RootClone<'slot, Ptr, RootMut<'_, Ptr>>
    for RootTypedMut<'slot, Ptr, Prev>
{
    type Out = RootMut<'slot, Ptr>;

    fn root_clone_from(self, other: RootMut<'_, Ptr>) -> Self::Out {
        let mut r = self.into_untyped();
        r.set_from(other);
        r
    }
}

unsafe impl<'slot, Ptr: Clone> RootClone<'slot, Ptr, Root<'_, Ptr>> for UnsetRoot<'slot, Ptr> {
    type Out = RootMut<'slot, Ptr>;

    fn root_clone_from(self, other: Root<'_, Ptr>) -> Self::Out {
        unsafe { self.set(other.ptr().clone()) }
    }
}

unsafe impl<'slot, Ptr: Clone> RootClone<'slot, Ptr, RootMut<'_, Ptr>> for UnsetRoot<'slot, Ptr> {
    type Out = RootMut<'slot, Ptr>;

    fn root_clone_from(self, other: RootMut<'_, Ptr>) -> Self::Out {
        unsafe { self.set(other.ptr().clone()) }
    }
}

unsafe impl<'slot, Ptr: Clone> RootClone<'slot, Ptr, &RootMut<'_, Ptr>> for UnsetRoot<'slot, Ptr> {
    type Out = RootMut<'slot, Ptr>;

    fn root_clone_from(self, other: &RootMut<'_, Ptr>) -> Self::Out {
        unsafe { self.set(other.ptr().clone()) }
    }
}

unsafe impl<'slot, Ptr: Clone + FromInCx<T>, T: 'slot> RootClone<'slot, Ptr, RootTypedMut<'_, Ptr, T>>
    for UnsetRoot<'slot, Ptr>
{
    type Out = RootTypedMut<'slot, Ptr, T>;

    fn root_clone_from(self, other: RootTypedMut<'_, Ptr, T>) -> Self::Out {
        unsafe { self.overwrite_root(other.as_untyped().ptr().clone()) }
    }
}

unsafe impl<'slot, Ptr: Clone + FromInCx<T>, T: 'slot> RootClone<'slot, Ptr, &RootTypedMut<'_, Ptr, T>>
    for UnsetRoot<'slot, Ptr>
{
    type Out = RootTypedMut<'slot, Ptr, T>;

    fn root_clone_from(self, other: &RootTypedMut<'_, Ptr, T>) -> Self::Out {
        unsafe { self.overwrite_root(other.as_untyped().ptr().clone()) }
    }
}

// ================================================
// From impls
// These should all have fully safe implementations
// ================================================

impl<'slot, 'a, Ptr> From<&'a RootMut<'slot, Ptr>> for Root<'a, Ptr> {
    fn from(value: &'a RootMut<'slot, Ptr>) -> Self {
        value.to_root()
    }
}

impl<'slot, Ptr> From<RootMut<'slot, Ptr>> for Root<'slot, Ptr> {
    fn from(value: RootMut<'slot, Ptr>) -> Self {
        value.into_root()
    }
}

impl<'slot, Ptr, T> From<RootTypedMut<'slot, Ptr, T>> for Root<'slot, Ptr> {
    fn from(value: RootTypedMut<'slot, Ptr, T>) -> Self {
        value.into_untyped().into_root()
    }
}

impl<'slot, 'a, Ptr, T> From<&'a RootTypedMut<'slot, Ptr, T>> for Root<'a, Ptr> {
    fn from(value: &'a RootTypedMut<'slot, Ptr, T>) -> Self {
        *value.as_untyped()
    }
}

impl<'slot, Ptr, T> From<RootTypedMut<'slot, Ptr, T>> for RootMut<'slot, Ptr> {
    fn from(value: RootTypedMut<'slot, Ptr, T>) -> Self {
        value.into_untyped()
    }
}
