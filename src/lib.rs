use std::{alloc::Layout, ptr::{self, NonNull}};

pub mod roots;
pub mod alloc;
pub mod trace;
pub mod collect;
mod trace_impls;
mod raw_box;

mod sorta_poly;
pub use alloc::GcAllocator;
pub use sorta_poly::*;


/// Main memory managed context
///
/// You'll need this to do just about anything.
///
/// # Safety
///
/// The safety of this trait is somewhat subtle, but should be somewhat difficult to accidentally
/// mess up. Basically, just make sure `Alloc`, `Obj`, and `Ptr` satisfy their safety obligations
/// and that [`root_base`] and [`allocator`] always return the same thing.
///
/// The only important safety concern is that pointers and tracing from two different `Context`s
/// cannot be mixed together. In practice this likely means only implementing `Context` once and
/// ensuring that only one context can be constructed (either globally or per-thread if it's not
/// `Sync`). 
///
/// [`root_base`]: `Context::root_base`
/// [`allocator`]: `Context::allocator`
pub unsafe trait Context: Sized {
    type Ptr: Pointer;
    type Obj: Object<Self::Ptr> + ?Sized;
    type Alloc: GcAllocator;

    fn root_base(&self) -> &roots::RootSentinel<Self::Ptr>;
    fn allocator(&self) -> &Self::Alloc;

    /// standard allocation routine. Returns an *unrooted* pointer to `val` that has been allocated
    /// with `self.allocator()`. This routine may cause the garbage collector to run (hence why we
    /// take a mutable reference to `self`), but the returned pointer is guaranteed to be valid.
    ///
    /// Note that calling this procedure twice in a row without rooting the first return means the
    /// the first returned pointer may be dangling
    fn alloc<T>(&mut self, val: T) -> Self::Ptr
    where 
        Self::Ptr: FromInCx<T>
    {
        let pressure = self.allocator().pressure();
        // collect at ~80% pressure
        if pressure as u32 * 100 / (u8::MAX as u32) > 80 {
            eprintln!("automatic collection started (pressure = {percent:4.1}%)",
                percent = (pressure as f32 / u8::MAX as f32) * 100.0);
            self.collect();
        }

        FromInCx::from_cx_unguarded(self, val)
    }
}

pub trait ContextExt: Context {
    fn collect(&mut self) {
        // Safety: we take a mutable reference to `Self`, so according the the safety invariants of
        // `Context`, no new objects can be allocated
        unsafe { collect::collect(self) };
    }
}

impl<T: Context> ContextExt for T { }


/// Object managed by the garbage collector. Note that this effectively implements
/// [`Trace`][trace::Trace] via the [`Pointer`] implementation.
///
/// An important affordance of `Object` is that it can be implemented on both sized and unsized
/// types, and also "fake" sized types. That is to say, types with their metadata stored inline.
///
/// # Safety
///
/// If `Self: !Sized`, [`Object::fatten`] must be overridden to acquire a valid fat pointer
///
/// If `Self` is a "fake" sized type, [`Object::finalize_in_place`] and [`Object::actual_layout`]
/// must be overridden. It would be a good idea to set the drop implementation as just
/// [`unreachable!`].
///
/// Other than that, *no shenanigans*
pub unsafe trait Object<Ptr> {
    /// Get a fat pointer from a thin pointer. If `Self: Sized`, this can be implemented as just a
    /// cast.
    /// 
    /// # Safety
    ///
    /// `this` must be a valid "thinned" pointer to `Self`
    ///
    /// Effectively, it mean `this` is acquired by:
    // TODO: make this compile
    /// ```compile_fail
    /// let ptr: Ptr = /* ... */;
    /// let this = unsafe { NonNull::new_unchecked(ptr.get_obj().unwrap().as_ptr() as *mut ()) }
    /// ```
    unsafe fn fatten(this: NonNull<()>) -> NonNull<Self> {
        assert_eq!(size_of::<*mut Self>(), size_of::<usize>(), "Unsized `Object' impls must override `fatten'");
        // Safety: the above assertion proves Self is sized
        unsafe { std::mem::transmute_copy(&this) }
    }

    /// if `Self` is unsized in a way that is unrepresentable normally, this function can be used
    /// to return the actual layout
    fn actual_layout(&self) -> Layout {
        Layout::for_value(self)
    }

    /// Run the "finalizer" for `this`
    ///
    /// # Safety
    ///
    /// Effectively the same as [`ptr::drop_in_place`] (the default impl just forwards to it), but
    /// this can be overridden to accommodate "fake" `Sized`
    unsafe fn finalize_in_place(this: NonNull<Self>) {
        unsafe { ptr::drop_in_place(this.as_ptr()) }
    }
}

/// Trait marking a pointer managed by the garbage collector
///
/// # Safety
///
/// I don't know the precise safety requirements, but in general, it is "no shenanigans"
///
/// Importantly, `Self` must not contain interior mutability (this is conservative, but you should
/// need a mutable reference to change what it's pointing at).
pub unsafe trait Pointer: Sized {
    type Obj: Object<Self> + ?Sized;

    /// get a pointer to the object, if it lives on the heap. This returns an option so that we can
    /// store values inline.
    fn get_obj(&self) -> Option<NonNull<Self::Obj>>;

    /// In cases where `Obj` represents a partial object (e.g. dynamically sized but with a thin
    /// pointer), this method allows for accessing parts of the object that normally wouldn't be
    /// allowed since it's outside the reference. If `Self::Obj` implements
    /// [`Trace`][trace::Trace], the implementation can just be: 
    ///
    // TODO: make this compile
    /// ```compile_fail
    /// unsafe { self.get_obj().unwrap().as_ref().trace(tr) }
    /// ```
    ///
    /// # Safety
    ///
    /// `self.get_obj()` is `Some(_)`, and the pointer is dereferenceable
    unsafe fn trace_object(&self, tr: &mut trace::Tracer<Self>);
}
