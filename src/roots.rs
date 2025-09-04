use std::{cell::Cell, marker::{PhantomData, PhantomPinned}, mem::{transmute, transmute_copy, MaybeUninit}, ops::{Deref, DerefMut}, pin::Pin, ptr::NonNull};

use crate::{FromInCx, Pointer};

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

    /// Partially links to the root list. You will probably always call this via [`crate::root!`]
    ///
    /// This links only `prev` to the main root. This lets us store the pointer to base without
    /// risking collection trying to follow an uninit pointer
    pub fn link_partial<'slot>(self: Pin<&'slot mut Self>, base: &RootSentinel<Ptr>) -> UnsetRoot<'slot, Ptr> {
        let prev : NonNull<RootInner<Ptr>> = unsafe { NonNull::new_unchecked((&raw const *base.inner.as_ptr()) as *mut _) };
        self.prev.set(prev);
        UnsetRoot { root: self }
    }

    /// Finish linking to the root list
    ///
    /// ## Safety:
    /// In addition to this library's implicit lifetimes, the value must have been set.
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
            debug_assert_eq!(next, NonNull::dangling(), "root list is corrupted");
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
    pub unsafe fn set(self, p: Ptr) -> RootMut<'a, Ptr> {
        let mut root = unsafe { self.root.link_finish() };
        let mut dest = unsafe { root.as_mut().map_unchecked_mut(|r| &mut r.p ) };
        // set via Pin::set so that hopefully we avoid invalid retagging?
        dest.set(MaybeUninit::new(p));
        RootMut { root }
    }

    pub fn set_from<'prev, R>(self, p: R) -> RootMut<'a, Ptr> where
        'a: 'prev,
        Ptr: Clone,
        R: Into<Root<'prev, Ptr>>
    {
        unsafe { self.set(p.into().get_ptr().clone()) }
    }
}

// repr transparent since RootMut::deref is implemented via transmute
#[repr(transparent)]
pub struct Root<'slot, Ptr> {
    root: Pin<&'slot RootInner<Ptr>>
}

impl<'slot, Ptr: Pointer> Root<'slot, Ptr> {
    pub fn get_ref(&self) -> Option<&Ptr::Obj> {
        let p = unsafe { self.root.p.assume_init_ref().get_obj()? };
        unsafe { Some(p.as_ref()) }
    }

    pub fn get_raw(self) -> Option<NonNull<Ptr::Obj>> {
        unsafe { self.root.p.assume_init_ref().get_obj() }
    }
}

impl<'slot, Ptr> Root<'slot, Ptr> {
    pub fn get_variant<'a, T>(&'a self) -> Option<&'a T> where Ptr: FromInCx<T> {
        unsafe { Ptr::get_from_ptr(self.get_ptr()) }
    }

    pub unsafe fn get_variant_unchecked<'a, T>(&'a self) -> &'a T where Ptr: FromInCx<T> {
        unsafe { Ptr::get_from_ptr_unchecked(self.get_ptr()) }
    }
}

impl<'slot, Ptr> Root<'slot, Ptr> {
    pub fn get_ptr(&self) -> &'slot Ptr {
        unsafe { self.root.get_ref().p.assume_init_ref() }
    }
}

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
    pub unsafe fn set(&mut self, p: Ptr) {
        let _ = unsafe { self.root.as_mut().map_unchecked_mut(|r| r.p.write(p)) };
    }

    pub fn set_from<'a, R>(&mut self, p: R)
    where 
        'slot: 'a,
        R: Into<Root<'a, Ptr>>,
        Ptr: Clone
    {
        unsafe { self.set(p.into().get_ptr().clone()) };
    }

    pub fn get_ptr(&self) -> &Ptr {
        self.to_root().get_ptr()
    }

    pub fn to_root<'a>(&'a self) -> Root<'a, Ptr> {
        // use transmute_copy since we take a reference
        unsafe { transmute_copy::<Self, Root<'a, Ptr>>(self) }
    }

    pub fn into_root(self) -> Root<'slot, Ptr> {
        unsafe { transmute::<Self, Root<'slot, Ptr>>(self) }
    }

    pub unsafe fn into_typed<T>(self) -> RootTypedMut<'slot, Ptr, T> {
        unsafe { transmute(self) }
    }
}

impl<'slot, Ptr, T> From<RootTypedMut<'slot, Ptr, T>> for RootMut<'slot, Ptr> {
    fn from(value: RootTypedMut<'slot, Ptr, T>) -> Self {
        value.into_untyped()
    }
}

impl<'slot, Ptr> RootMut<'slot, Ptr>
{
    pub fn get_variant_mut<'a, T>(&'a mut self) -> Option<RootTypedMut<'a, Ptr, T>> 
    where Ptr: FromInCx<T>
    {
        // we don't store the actual pointer in a typed root, so this is just to check the variant
        let _p: &T = unsafe { Ptr::get_from_ptr(self.get_ptr())? };
        Some(RootTypedMut {
            root: self.root.as_mut(),
            _item: PhantomData,
        })
    }

    pub unsafe fn get_variant_mut_unchecked<'a, T>(&'a mut self) -> RootTypedMut<'a, Ptr, T> 
    where Ptr: FromInCx<T>
    {
        RootTypedMut {
            root: self.root.as_mut(),
            _item: PhantomData,
        }
    }
}

/// an owned root that can be passed around freely
// repr transparent since deref is implemented via transmute
#[repr(transparent)]
pub struct RootOwned<Ptr> {
    root: Pin<Box<RootInner<Ptr>>>
}

impl<Ptr: 'static> Deref for RootOwned<Ptr> {
    type Target = RootMut<'static, Ptr>;

    fn deref(&self) -> &Self::Target {
        unsafe { std::mem::transmute(self) }
    }
}

impl<Ptr: 'static> DerefMut for RootOwned<Ptr> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        unsafe { std::mem::transmute(self) }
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
    pub fn as_untyped<'a>(&'a self) -> &'a Root<'slot, Ptr> {
        unsafe { std::mem::transmute(self) }
    }

    pub fn into_untyped(self) -> RootMut<'slot, Ptr> {
        unsafe { std::mem::transmute(self) }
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

/// Typed root that owns the managed value, so it can be mutated
///
/// The `Mut` refers to the root itself, not the item. In the general case, we can't get an
/// exclusive reference to the Pointee since Gc'd items are generally going to me marked as
/// `'static`. We *can* get an exclusive reference right after it's been created, but that will
/// have to be implemented in the future.
///
// repr transparent because as_untyped is implemented via transmute
#[repr(transparent)]
pub struct RootTypedExclusive<'slot, Ptr, T> {
    root: Pin<&'slot mut RootInner<Ptr>>,
    _item: PhantomData<&'slot T>,
}

impl<'slot, Ptr, T> RootTypedExclusive<'slot, Ptr, T> {
    pub fn as_untyped<'a>(&'a self) -> &'a Root<'slot, Ptr> {
        unsafe { std::mem::transmute(self) }
    }

    pub fn into_untyped(self) -> RootMut<'slot, Ptr> {
        unsafe { std::mem::transmute(self) }
    }
}

impl<'slot, Ptr, T> Deref for RootTypedExclusive<'slot, Ptr, T>
    where Ptr: FromInCx<T>
{
    type Target = T;

    fn deref(&self) -> &Self::Target {
        unsafe { self.as_untyped().get_variant_unchecked() }
    }
}

impl<'slot, Ptr, T> DerefMut for RootTypedExclusive<'slot, Ptr, T>
    where Ptr: FromInCx<T>
{
    fn deref_mut(&mut self) -> &mut Self::Target {
        todo!()
    }
}




/// internal helper type
pub struct TypeMarker<T>(PhantomData<T>);
impl<T: 'static> TypeMarker<T> {
    pub const fn new(_: &T) -> Self {
        TypeMarker(PhantomData)
    }

    /// immediately forwards to [`RootOverwrite::overwrite_root`]
    pub unsafe fn fwd_overwrite_root<'slot, Ptr, R>(self, root: R, ptr: Ptr) -> R::Out<T>
    where
        R: RootOverwrite<'slot, Ptr>
    {
        unsafe { root.overwrite_root(ptr) }
    }
}

/// marker trait to allow writing a typed `Ptr` to get the equivalent typed root
pub unsafe trait RootOverwrite<'slot, Ptr> {
    type Out<T: 'slot>;
    unsafe fn overwrite_root<T>(self, ptr: Ptr) -> Self::Out<T>;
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

    unsafe fn overwrite_root<T>(mut self, ptr: Ptr) -> Self::Out<T> {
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

pub unsafe trait RootClone<'slot, Ptr, Other> {
    type Out: 'slot;
    fn root_clone_from(self, other: Other) -> Self::Out;
}

unsafe impl<'slot, Ptr: Clone> RootClone<'slot, Ptr, Root<'_, Ptr>> for RootMut<'slot, Ptr> {
    type Out = RootMut<'slot, Ptr>;

    fn root_clone_from(mut self, other: Root<'_, Ptr>) -> Self::Out {
        unsafe { self.set(other.get_ptr().clone()) };
        self
    }
}

unsafe impl<'slot, Ptr: Clone> RootClone<'slot, Ptr, RootMut<'_, Ptr>> for RootMut<'slot, Ptr> {
    type Out = RootMut<'slot, Ptr>;

    fn root_clone_from(mut self, other: RootMut<'_, Ptr>) -> Self::Out {
        unsafe { self.set(other.get_ptr().clone()) };
        self
    }
}

unsafe impl<'slot, Ptr: Clone, T: 'slot> RootClone<'slot, Ptr, RootTypedMut<'_, Ptr, T>> for RootMut<'slot, Ptr> {
    type Out = RootTypedMut<'slot, Ptr, T>;

    fn root_clone_from(self, other: RootTypedMut<'_, Ptr, T>) -> Self::Out {
        unsafe { self.overwrite_root(other.as_untyped().get_ptr().clone()) }
    }
}

unsafe impl<'slot, Ptr: Clone, T: 'slot, Prev> RootClone<'slot, Ptr, &RootTypedMut<'_, Ptr, T>> for RootTypedMut<'slot, Ptr, Prev> {
    type Out = RootTypedMut<'slot, Ptr, T>;

    fn root_clone_from(self, other: &RootTypedMut<'_, Ptr, T>) -> Self::Out {
        unsafe { self.overwrite_root(other.as_untyped().get_ptr().clone()) }
    }
}

unsafe impl<'slot, Ptr: Clone, Prev> RootClone<'slot, Ptr, RootMut<'_, Ptr>> for RootTypedMut<'slot, Ptr, Prev> {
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
        unsafe { self.set(other.get_ptr().clone()) }
    }
}

unsafe impl<'slot, Ptr: Clone> RootClone<'slot, Ptr, RootMut<'_, Ptr>> for UnsetRoot<'slot, Ptr> {
    type Out = RootMut<'slot, Ptr>;

    fn root_clone_from(self, other: RootMut<'_, Ptr>) -> Self::Out {
        unsafe { self.set(other.get_ptr().clone()) }
    }
}

unsafe impl<'slot, Ptr: Clone> RootClone<'slot, Ptr, &RootMut<'_, Ptr>> for UnsetRoot<'slot, Ptr> {
    type Out = RootMut<'slot, Ptr>;

    fn root_clone_from(self, other: &RootMut<'_, Ptr>) -> Self::Out {
        unsafe { self.set(other.get_ptr().clone()) }
    }
}

unsafe impl<'slot, Ptr: Clone, T: 'slot> RootClone<'slot, Ptr, RootTypedMut<'_, Ptr, T>> for UnsetRoot<'slot, Ptr> {
    type Out = RootTypedMut<'slot, Ptr, T>;

    fn root_clone_from(self, other: RootTypedMut<'_, Ptr, T>) -> Self::Out {
        unsafe { self.overwrite_root(other.as_untyped().get_ptr().clone()) }
    }
}

unsafe impl<'slot, Ptr: Clone, T: 'slot> RootClone<'slot, Ptr, &RootTypedMut<'_, Ptr, T>> for UnsetRoot<'slot, Ptr> {
    type Out = RootTypedMut<'slot, Ptr, T>;

    fn root_clone_from(self, other: &RootTypedMut<'_, Ptr, T>) -> Self::Out {
        unsafe { self.overwrite_root(other.as_untyped().get_ptr().clone()) }
    }
}

pub struct RootSentinel<Ptr> {
    inner: NonNull<RootInner<Ptr>>
}

impl<Ptr> RootSentinel<Ptr> {
    /// Safety: I'm not sure yet
    pub unsafe fn new() -> Self {
        let inner = Box::leak(Box::new(RootInner::uninit())); 
        inner.prev.set(NonNull::from(&*inner));
        inner.next.set(NonNull::from(&*inner));
        Self { inner: NonNull::from(inner) }
    }

    /// Safety: no roots may be dropped while iterating
    pub(crate) unsafe fn iter(&self) -> impl Iterator<Item = *const RootInner<Ptr>> {
        let mut curr: *const RootInner<_> = self.inner.as_ptr();
        let end = curr;
        std::iter::from_fn(move || {
            unsafe { curr = (*curr).next.get().as_ptr() };
            (curr != end).then_some(curr) 
        })
    }
}

impl<Ptr> Drop for RootSentinel<Ptr> {
    fn drop(&mut self) {
        let _ = unsafe { Box::from_raw(self.inner.as_ptr()) };
    }
}

#[macro_export]
macro_rules! root {
    ($cx:expr => $($idt:ident),* $(,)?) => {
        let base_root = $crate::Context::root_base(&$cx);
        $(
        let $idt = $crate::roots::RootInner::uninit();
        let $idt = ::std::pin::pin!($idt);
        let $idt = $crate::roots::RootInner::link_partial($idt, base_root);
        )*
    };
}

#[macro_export]
macro_rules! root_alloc {
    ($cx:expr => $idt1:ident $($idt2:ident)? = $val:expr) => {
        let val = $val;
        let marker = $crate::roots::TypeMarker::new(&val);
        let p = $crate::FromInCx::from_cx_unguarded(&$cx, val);
        let $idt1 $($idt2)? = unsafe { 
            $crate::roots::TypeMarker::fwd_overwrite_root(marker, $crate::root_alloc!(@idt $idt1 $($idt2)?), p)
        };
    };

    (@idt mut $root:ident) => { $root };
    (@idt $root:ident) => { $root };
}
