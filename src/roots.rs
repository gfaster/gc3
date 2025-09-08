#![deny(clippy::transmute_undefined_repr)]
use std::{cell::Cell, marker::{PhantomData, PhantomPinned}, mem::{transmute, transmute_copy, MaybeUninit}, ops::{Deref, DerefMut}, pin::Pin, ptr::NonNull};

use crate::{Context, FromInCx, Pointer};

mod convert;
pub use convert::*;
pub mod root_ref;
pub use root_ref::*;

pub struct RootInner<Ptr> {
    prev: Cell<NonNull<RootInner<Ptr>>>,
    next: Cell<NonNull<RootInner<Ptr>>>,
    pub(crate) p: MaybeUninit<Ptr>,
    _unpin: PhantomPinned,
}

impl<Ptr> RootInner<Ptr> {
    pub const fn uninit() -> Self {
        RootInner {
            prev: Cell::new(NonNull::dangling()),
            next: Cell::new(NonNull::dangling()),
            p: MaybeUninit::uninit(),
            _unpin: PhantomPinned
        }
    }

    /// Fully link `self`
    ///
    /// # Safety
    ///
    /// The value must have been set
    pub unsafe fn link_in_place(mut self: Pin<&mut Self>, base: &RootSentinel<Ptr>) {
        self.as_mut().link_partial(base);
        unsafe { self.as_mut().link_finish() };
    }

    /// Partially links to the root list. You will probably always call this via [`root!`]
    ///
    /// This links only `prev` to the main root. This lets us store the pointer to base without
    /// risking collection trying to follow an uninit pointer
    pub fn link_partial<'slot>(self: Pin<&'slot mut Self>, base: &RootSentinel<Ptr>) -> UnsetRoot<'slot, Ptr> {
        self.prev.set(base.inner);
        UnsetRoot { root: self }
    }

    /// Finish linking to the root list
    ///
    /// # Safety
    ///
    /// The value must have been set and [`Self::link_partial`] called
    unsafe fn link_finish<'slot>(self: Pin<&'slot mut Self>) -> Pin<&'slot mut Self> {
        let base = self.prev.get();
        let next = unsafe { base.as_ref().next.get() };
        debug_assert_ne!(next, self.next.get(), "root is not partially linked (either unlink or fully linked)");
        // If you're looking at this and thinking: "this looks pretty cursed", you'd be right!
        //
        // We're exploiting what is *technically* Undefined Behavior regarding aliasing of Pin in
        // order to pass Miri. In order to allow for keeping &mut accross await boundaries, Pin
        // allows for a hole in mutable aliasing, but we have to construct the pointer directly
        // from the Pin, and not from a reference.
        let this = unsafe { std::mem::transmute_copy::<Pin<&'slot mut Self>, NonNull<Self>>(&self) };

        // Since we're dealing only with raw pointers, there's a whole lot of aliasing analysis
        // that we lose out on, which is particularly sad here because we use quite a bit of both
        // stack space and instructions unnecessarily
        //
        // this little dance effectively just does the following two lines, but we create mutable
        // references to the inside to aid in the compiler's aliasing analysis. We know these
        // fields can't alias since the roots themselves are separately allocated objects.
        //
        // empirically, this is at best a minor improvement.
        /*
        unsafe { (*next.as_ptr()).prev.set(this); }
        unsafe { (*base.as_ptr()).next.set(this); }
        */
        self.next.set(next);
        self.prev.set(base);
        let next_prev = unsafe { &mut *(*next.as_ptr()).prev.as_ptr() };
        let base_next = unsafe { &mut *(*base.as_ptr()).next.as_ptr() };
        *next_prev = this;
        *base_next = this;
        self
    }
}

impl<Ptr> Drop for RootInner<Ptr> {
    fn drop(&mut self) {
        let prev = self.prev.get();
        let next = self.next.get();
        // if the links don't match up, this root was never initialized (and self.next is dangling)
        if unsafe {(*prev.as_ptr()).next.get().as_ptr() != self} {
            // You can't rely on NonNull::dangling to be a sentinal value since it could be a valid
            // object. If NonNull::dangling was a valid object, then this assertion wouldn't fail,
            // but that's one false-negative in a sea of true-positives.
            debug_assert_eq!(next, NonNull::dangling(), "root list is likely corrupted");
            return
        }

        // this little dance effectively just does the following two lines, but we create mutable
        // references to the inside to aid in the compiler's aliasing analysis. We know these
        // fields can't alias since the roots themselves are separately allocated objects.
        /*
        unsafe { (*next.as_ptr()).prev.set(prev) };
        unsafe { (*prev.as_ptr()).next.set(next) };
        */
        let next_prev = unsafe { &mut *(*next.as_ptr()).prev.as_ptr() };
        let prev_next = unsafe { &mut *(*prev.as_ptr()).next.as_ptr() };
        *next_prev = prev;
        *prev_next = next;
    }
}

/// partially uninit root - root list is initialized but pointer is not
pub struct UnsetRoot<'a, Ptr> {
    root: Pin<&'a mut RootInner<Ptr>>
}

impl<'a, Ptr> UnsetRoot<'a, Ptr> {
    /// Set the underying pointer to `p`
    ///
    /// # Safety
    ///
    /// - `p` must be valid (not freed by GC)
    pub unsafe fn set(self, p: Ptr) -> RootMut<'a, Ptr> {
        let mut root = unsafe { self.root.link_finish() };
        let mut dest = unsafe { root.as_mut().map_unchecked_mut(|r| &mut r.p ) };
        // set via Pin::set so that hopefully we avoid invalid retagging?
        dest.set(MaybeUninit::new(p));
        RootMut { root }
    }

    /// Set the underying pointer by cloning from another root
    pub fn set_from<'prev, R>(self, p: R) -> RootMut<'a, Ptr> where
        Ptr: Clone + 'prev,
        R: Into<Root<'prev, Ptr>>
    {
        unsafe { self.set(p.into().ptr().clone()) }
    }
}

// repr transparent since RootMut::deref is implemented via transmute
// TODO: can I merge Root{,Uninit,Mut,Owned} by making them generic over &Ptr, &Uninit<Ptr>, 
// &mut Ptr, Box<Ptr>, etc.?
#[repr(transparent)]
pub struct Root<'slot, Ptr> {
    root: Pin<&'slot RootInner<Ptr>>
}

impl<'slot, Ptr: Pointer> Root<'slot, Ptr> {
    pub fn get_ref(&self) -> Option<&Ptr::Obj> {
        self.get_raw().map(|p| unsafe { p.as_ref() })
    }

    pub fn get_raw(self) -> Option<NonNull<Ptr::Obj>> {
        unsafe { self.root.p.assume_init_ref().get_obj() }
    }
}

impl<'slot, Ptr> Root<'slot, Ptr> {
    /// Attempt to downcast using [`FromInCx::get_from_ptr`]. See the documentation on [`FromInCx`]
    /// for discussion on its caveats
    pub fn get_variant<T>(&self) -> Option<&T> where Ptr: FromInCx<T> {
        unsafe { Ptr::get_from_ptr(self.ptr()) }
    }

    /// Attempt to downcast using [`FromInCx::get_from_ptr_unchecked`]. See the documentation on
    /// on [`FromInCx`] for discussion on its caveats
    ///
    /// # Safety
    ///
    /// - `self` must have type `T`
    pub unsafe fn get_variant_unchecked<T>(&self) -> &T where Ptr: FromInCx<T> {
        unsafe { Ptr::get_from_ptr_unchecked(self.ptr()) }
    }
}

impl<'slot, Ptr> Root<'slot, Ptr> {
    // get a reference to the underlying pointer
    pub fn ptr(&self) -> &'slot Ptr {
        unsafe { self.root.get_ref().p.assume_init_ref() }
    }
}


impl<Ptr> Clone for Root<'_, Ptr> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<Ptr> Copy for Root<'_, Ptr> { }

// repr transparent since deref (both to and from) is implemented via transmute
//
// since Root is Copy, it would be unsound to implement Deref to it
#[repr(transparent)]
pub struct RootMut<'slot, Ptr> {
    root: Pin<&'slot mut RootInner<Ptr>>
}

impl<'slot, Ptr> RootMut<'slot, Ptr> {
    /// Set the underying pointer to `p`
    ///
    /// # Safety
    ///
    /// - `p` must be valid (not freed by GC)
    pub unsafe fn set(&mut self, p: Ptr) {
        let _ = unsafe { self.root.as_mut().map_unchecked_mut(|r| r.p.write(p)) };
    }

    /// Set the underying pointer by cloning from another root
    pub fn set_from<'a, R>(&mut self, p: R)
    where 
        R: Into<Root<'a, Ptr>>,
        Ptr: Clone + 'a
    {
        unsafe { self.set(p.into().ptr().clone()) };
    }

    /// Get the underlying pointer
    pub fn ptr(&self) -> &Ptr {
        self.to_root().ptr()
    }

    /// Create a root by borrowing `self`
    pub fn to_root<'a>(&'a self) -> Root<'a, Ptr> {
        // use transmute_copy since we take a reference
        unsafe { transmute_copy::<Self, Root<'a, Ptr>>(self) }
    }

    /// Create a root by taking ownership of `self`
    pub fn into_root(self) -> Root<'slot, Ptr> {
        unsafe { transmute::<Self, Root<'slot, Ptr>>(self) }
    }

    /// Assume `Ptr` has type `T`
    ///
    /// # Safety
    ///
    /// - `Ptr` must point to a `T`
    pub unsafe fn into_typed<T>(self) -> RootTypedMut<'slot, Ptr, T>
    where Ptr: FromInCx<T>
    {
        unsafe { transmute(self) }
    }
}

impl<'slot, Ptr> RootMut<'slot, Ptr>
{
    /// Attempt to downcast variant.
    ///
    /// See [`FromInCx::get_from_ptr`] for caveats
    pub fn get_variant_mut<'a, T>(&'a mut self) -> Option<RootTypedMut<'a, Ptr, T>> 
    where Ptr: FromInCx<T>
    {
        // we don't store the actual pointer in a typed root, so this is just to check the variant
        let _p: &T = unsafe { Ptr::get_from_ptr(self.ptr())? };
        Some(RootTypedMut {
            root: self.root.as_mut(),
            _item: PhantomData,
        })
    }

    /// Downcast variant without checking type
    ///
    /// # Safety
    ///
    /// `self` must refer to a `T`
    pub unsafe fn get_variant_mut_unchecked<'a, T>(&'a mut self) -> RootTypedMut<'a, Ptr, T> 
    where Ptr: FromInCx<T>
    {
        RootTypedMut {
            root: self.root.as_mut(),
            _item: PhantomData,
        }
    }
}

/// An owned root that can be passed around freely
// repr transparent since deref is implemented via transmute
#[repr(transparent)]
pub struct RootOwned<Ptr> {
    root: Pin<Box<RootInner<Ptr>>>
}

impl<Ptr> RootOwned<Ptr> {
    /// Construct a new owned root from `self`
    ///
    /// # Safety
    ///
    /// `ptr` must be valid
    pub unsafe fn from_ptr<Cx: Context<Ptr = Ptr>>(cx: &Cx, ptr: Ptr) -> Self {
        let mut root = Box::pin(RootInner::uninit());
        unsafe { root.as_mut().link_partial(cx.root_base()).set(ptr); }
        unsafe { root.as_mut().link_finish(); }
        RootOwned { root }
    }
}

// this doesn't work with any lifetime other than 'static
impl<Ptr: 'static> Deref for RootOwned<Ptr> {
    type Target = RootMut<'static, Ptr>;

    fn deref(&self) -> &Self::Target {
        // I believe this is safe...
        // We're not transmuting a shared reference into a mutable reference, we're transmuting a
        // <shared reference to an owned reference> 
        // into a 
        // <shared reference to a mutable reference>
        unsafe { std::mem::transmute(self) }
    }
}

impl<Ptr: 'static> DerefMut for RootOwned<Ptr> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        // Safety: this is semantically just Pin::as_mut, but we have a transparent wrapper
        unsafe { transmute(self) }
    }
}

/// Typed root
///
/// The `Mut` refers to the root itself, not the item. In the general case, we can't get an
/// exclusive reference to the Pointee since Gc'd items are generally going to me marked as
/// `'static`. We *can* get an exclusive reference right after it's been created, but that will
/// have to be implemented in the future.
///
// repr transparent because as_untyped is implemented via transmute
#[repr(transparent)]
pub struct RootTypedMut<'slot, Ptr, T> {
    root: Pin<&'slot mut RootInner<Ptr>>,
    _item: PhantomData<&'slot T>,
}

impl<'slot, Ptr, T> RootTypedMut<'slot, Ptr, T> {
    pub fn as_untyped<'a>(&'a self) -> &'a Root<'a, Ptr> {
        unsafe { std::mem::transmute(self) }
    }

    pub fn to_untyped<'a>(&'a self) -> Root<'a, Ptr> {
        *self.as_untyped()
    }

    pub fn into_untyped(self) -> RootMut<'slot, Ptr> {
        RootMut { root: self.root }
    }
}

impl<'slot, Ptr, T> Deref for RootTypedMut<'slot, Ptr, T>
    where Ptr: FromInCx<T>
{
    type Target = T;

    fn deref(&self) -> &Self::Target {
        unsafe { self.as_untyped().get_variant_unchecked() }
    }
}

/// an owned root that can be passed around freely
// repr transparent since deref is implemented via transmute
#[repr(transparent)]
pub struct RootTypedOwned<Ptr, T> {
    root: RootOwned<Ptr>,
    _ph: PhantomData<T>
}

impl<Ptr: FromInCx<T>, T> RootTypedOwned<Ptr, T> {
    pub fn new<Cx: Context<Ptr = Ptr>>(cx: &mut Cx, val: T) -> Self {
        let ptr = cx.alloc(val);
        let root = unsafe { RootOwned::from_ptr(cx, ptr) };
        RootTypedOwned { root, _ph: PhantomData }
    }
}

// this doesn't work with any lifetime other than 'static
impl<Ptr: 'static, T: 'static> Deref for RootTypedOwned<Ptr, T> {
    type Target = RootTypedMut<'static, Ptr, T>;

    fn deref(&self) -> &Self::Target {
        // I believe this is safe...
        // We're not transmuting a shared reference into a mutable reference, we're transmuting a
        // <shared reference to an owned reference> 
        // into a 
        // <shared reference to a mutable reference>
        unsafe { std::mem::transmute(self) }
    }
}

impl<Ptr: 'static, T: 'static> DerefMut for RootTypedOwned<Ptr, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        // Safety: this is semantically just Pin::as_mut, but we have a transparent wrapper
        unsafe { transmute(self) }
    }
}

/// internal helper type
pub struct TypeMarker<T>(PhantomData<T>);
impl<T: 'static> TypeMarker<T> {
    pub const fn new(_: &T) -> Self {
        TypeMarker(PhantomData)
    }

    /// immediately forwards to [`RootOverwrite::overwrite_root`]
    ///
    /// # Safety
    ///
    /// See: [`RootOverwrite::overwrite_root`]
    pub unsafe fn fwd_overwrite_root<'slot, Ptr, R>(self, root: R, ptr: Ptr) -> R::Out<T>
    where
        Ptr: FromInCx<T>,
        R: RootOverwrite<'slot, Ptr>
    {
        unsafe { root.overwrite_root(ptr) }
    }
}


pub struct RootSentinel<Ptr> {
    inner: NonNull<RootInner<Ptr>>
}

impl<Ptr> RootSentinel<Ptr> {
    pub fn new() -> Self {
        let inner = Box::leak(Box::new(RootInner::uninit())); 
        inner.prev.set(NonNull::from(&*inner));
        inner.next.set(NonNull::from(&*inner));
        Self { inner: NonNull::from(inner) }
    }

    /// # Safety
    ///
    /// no roots may be dropped while iterating
    pub(crate) unsafe fn iter(&self) -> impl Iterator<Item = *const RootInner<Ptr>> + use<'_, Ptr> {
        let mut curr: *const RootInner<_> = self.inner.as_ptr();
        let end = curr;
        std::iter::from_fn(move || {
            unsafe { curr = (*curr).next.get().as_ptr() };
            (curr != end).then_some(curr) 
        })
    }
}

impl<Ptr> Default for RootSentinel<Ptr> {
    fn default() -> Self {
        Self::new()
    }
}

impl<Ptr> Drop for RootSentinel<Ptr> {
    fn drop(&mut self) {
        let _ = unsafe { Box::from_raw(self.inner.as_ptr()) };
    }
}

#[macro_export]
macro_rules! root {
    ($cx:expr => $idt:ident = $other:expr) => {
        let base_root = $crate::Context::root_base(&$cx);
        let root = ::std::pin::pin!($crate::roots::RootInner::uninit());
        let linked = $crate::roots::RootInner::link_partial(root, base_root);
        let $idt = $crate::roots::RootClone::root_clone_from(linked, $other);
    };
    ($cx:expr => $($idt:ident),* $(,)?) => {
        let base_root = $crate::Context::root_base(&$cx);
        $(
        let root = ::std::pin::pin!($crate::roots::RootInner::uninit());
        let $idt = $crate::roots::RootInner::link_partial(root, base_root);
        )*
    };
}
pub use root;

#[macro_export]
macro_rules! root_alloc {
    ($cx:expr => $idt1:ident $($idt2:ident)? = $val:expr) => {
        let val = $val;
        let marker = $crate::roots::TypeMarker::new(&val);
        let p = $cx.alloc(val);
        let $idt1 $($idt2)? = unsafe { 
            $crate::roots::TypeMarker::fwd_overwrite_root(marker, $crate::root_alloc!(@idt $idt1 $($idt2)?), p)
        };
    };

    (@idt mut $root:ident) => { $root };
    (@idt $root:ident) => { $root };
}
pub use root_alloc;
