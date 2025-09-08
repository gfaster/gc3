use crate::{Context, Pointer};

/// Trait that identifies that a [`Pointer`] is capable of managing a type.
///
/// The reason this is its own trait is to allow for several potentially important features:
/// 1. Thin pointers to potentially unsized types
/// 2. Open type erasure (i.e. `Obj` cannot be represented as an enum)
/// 3. Complete type erasure (i.e. no type information stored)
///     - This is obviously very unsafe, but it is workable
/// 4. Values that live inline of [`Pointer`], e.g. through NaN-boxing
///
/// # Safety
///
/// - As long as `Self` is unchanged and rooted, [`get_from_ptr`] and
///   [`get_from_ptr_unchecked`] must return the same value (i.e. the pointee cannot change type).
///   This must also be upheld through "normal" transformations of `Self`, such as `clone` if it is
///   implemented.
/// - It must be safe to call [`get_from_ptr_unchecked`] on the value returned from
///   [`from_cx_unguarded`] (and it points to the newly managed object)
/// - If [`get_from_ptr`] returns `Some`, then that it must be safe to call
///   [`get_from_ptr_unchecked`]
///
/// [`get_from_ptr`]: `FromInCx::get_from_ptr`
/// [`get_from_ptr_unchecked`]: `FromInCx::get_from_ptr_unchecked`
/// [`from_cx_unguarded`]: `FromInCx::from_cx_unguarded`
pub unsafe trait FromInCx<T>: Pointer {
    /// Start managing `val` in `cx`, returning an unrooted pointer.
    ///
    /// This procedure may invoke the garbage collector, but the returned pointer is guaranteed to
    /// be valid. This means that two consecutive calls to this procedure without rooting the first
    /// value may invalidate it, although a [`Context`] implementation may provide an affordance to
    /// make this safe.
    fn from_cx_unguarded<Cx: Context<Ptr = Self>>(cx: &mut Cx, val: T) -> Self;

    /// Attempt to downcast `p`
    ///
    /// An implementation may choose for this to always return `None` or even call
    /// [`unimplemented!`] if type information is fully erased. This would not be a particularly
    /// pathological implementation, as we can still safely track type information at compile time
    /// through means such as [`RootTypedMut`].
    ///
    /// # Safety
    ///
    /// - `p` must not have been invalidated by garbage collection
    ///
    /// [`RootTypedMut`]: `crate::roots::RootTypedMut`
    unsafe fn get_from_ptr(p: &Self) -> Option<&T>;

    /// Downcast `p` without checking type validity
    ///
    /// If it hasn't been invalidated by garbage collection, it is safe to call this on the
    /// returned value of [`from_cx_unguarded`] with the same `T`, and it is guaranteed to return a
    /// pointer to that value.
    ///
    /// This may be valid even if [`get_from_ptr`] returns `None` or is unimplemented. See the
    /// discussion in the docs of [`get_from_ptr`].
    ///
    /// # Safety
    ///
    /// - `p` must have type `T`. Most likely, this implies that it was created by
    ///   [`from_cx_unguarded`] with `val: T`.
    /// - `p` must not have been invalidated by garbage collection
    ///
    /// [`get_from_ptr`]: `FromInCx::get_from_ptr`
    /// [`from_cx_unguarded`]: `FromInCx::from_cx_unguarded`
    unsafe fn get_from_ptr_unchecked(p: &Self) -> &T {
        unsafe { Self::get_from_ptr(p).unwrap_unchecked() }
    }
}
