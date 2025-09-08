use std::{alloc::Layout, ptr::NonNull};

mod std_alloc;
pub use std_alloc::StdAllocator;

/// Allocator with support for iterating allocations and storing a mark bit in the header.
///
/// I think I want to move more of the collection logic into this trait, and more tightly couple
/// the `Pointer` trait to this (in some way).
///
/// Features I want this trait to support (but that it can't right now):
///
/// - Allocations with write barriers
/// - Incremental marking and sweeping
/// - Implementation-specific marking behavior (e.g. tri-color marking)
/// - "on root" hooks
/// - Allocation age and generational behavior
///
/// Implementing write barriers in particular is going to be tricky because it needs to both be
/// sound in the presence of interior mutability and remain fast for reads.
///
/// # Safety
/// 
/// Here be dragons!
pub unsafe trait GcAllocator {
    /// Because of constraints in [`GcAllocator::iterate_allocations`], the returned allocation
    /// must always have at least the alignment of usize
    ///
    /// # Safety
    ///
    /// `layout` must not be zero I think?
    unsafe fn alloc(&self, layout: Layout) -> NonNull<u8>;

    /// Free an allocation
    ///
    /// # Safety
    ///
    /// `alloc` must have been returned by [`GcAllocator::alloc`] with the same layout
    unsafe fn free(&self, alloc: NonNull<u8>, layout: Layout);

    /// Set the mark of the allocation
    ///
    /// # Safety
    ///
    /// `alloc` must have been returned by [`GcAllocator::alloc`] with the same layout
    unsafe fn set_mark(alloc: NonNull<u8>, layout: Layout, mark: bool);

    /// Get the mark of the allocation
    ///
    /// # Safety
    ///
    /// `alloc` must have been returned by [`GcAllocator::alloc`] with the same layout
    unsafe fn get_mark(alloc: NonNull<u8>, layout: Layout) -> bool;

    /// memory pressure on a scale of 0 to 255. I haven't thought much about this API.
    fn pressure(&self) -> u8;

    /// helper for memory pressure management. Called when sweep is done.
    fn doing_collection(&self);

    // TODO: do I want to expose some way of storing extra bits in the header? Right now for the
    // dyn Any implementation, we have to use an extra byte (which will typically entail a lot of
    // padding) for a "high-align allocation" flag.

    /// Implementing this may be tricky because of the case of high alignment since the
    /// implementation still needs to be able to reconstruct the original allocation.
    ///
    /// The returned pointer must point to the beginning of allocations, which themselves must have
    /// been implicitly padded to `usize` alignment. The requirement for implementations of
    /// [`Object`] is that this is sufficient to compute the appropriate [`Layout`] and other
    /// information needed to properly free allocations. Note that this implies allocations need to
    /// either store enough information to re-compute alignment or ensure properly aligned
    /// allocations by construction.
    ///
    /// # Safety
    ///
    /// Must not free any allocations while iterating
    ///
    /// [`Object`]: crate::Object
    unsafe fn iterate_allocations(&self) -> impl Iterator<Item = NonNull<usize>>;
}


