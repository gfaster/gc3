use crate::{trace::{TraceResInner, Tracer}, Context, GcAllocator, Object, Pointer};



/// Run garbage collection - I'm not sure about the safety invariants
///
/// # Safety
///
/// Do your best!
pub unsafe fn collect<Cx: Context>(cx: &mut Cx) {
    let mut tracer = Tracer {
        buffer: vec![],
    };

    unsafe fn mark_and_trace<Cx: Context>(ptr: &Cx::Ptr, tracer: &mut Tracer<Cx::Ptr>) {
        let Some(obj) = ptr.get_obj() else { return; };

        let layout = unsafe { obj.as_ref().actual_layout() };

        // I didn't do it initially, but doing the marking even on the roots is likely good for
        // perf
        let marked = unsafe { Cx::Alloc::get_mark(obj.cast(), layout) };
        if marked { return; }

        unsafe { Cx::Alloc::set_mark(obj.cast(), layout, true) };

        unsafe { ptr.trace_object(tracer); }
    }

    // mark just the roots
    let base = cx.root_base();
    for root in unsafe { base.iter() } {
        // Safety: If the root is on the root list, then it's been initialized
        let ptr = unsafe { (*root).p.assume_init_ref() };

        unsafe { mark_and_trace::<Cx>(ptr, &mut tracer); }
    }

    // iterate over all unmarked objs
    while let Some(res) = tracer.buffer.pop() {
        match res.inner {
            TraceResInner::Struct(p, mut offs) => {
                while offs != 0 {
                    let off_cnt = offs.trailing_zeros();
                    debug_assert_eq!(1 << off_cnt, offs & offs.wrapping_neg());
                    offs ^= 1 << off_cnt;
                    let ptr = unsafe { p.cast::<Cx::Ptr>().add(off_cnt as usize).as_ref() };

                    unsafe { mark_and_trace::<Cx>(ptr, &mut tracer); }
                }
            },
            TraceResInner::Abort => todo!("abort garbage collection"),
            TraceResInner::Single(ptr) => {
                unsafe { mark_and_trace::<Cx>(&ptr, &mut tracer); }
            },
        };

    }

    // free or unmark every allocation
    let alc = cx.allocator();
    for allocation in unsafe { alc.iterate_allocations() } {
        let obj = unsafe { Cx::Obj::fatten(allocation.cast()) };
        let layout = Cx::Obj::actual_layout(unsafe { obj.as_ref() });
        
        let mark = unsafe { Cx::Alloc::get_mark(allocation.cast(), layout) };

        if mark {
            // reachable allocation - we'll just unset the mark
            unsafe { Cx::Alloc::set_mark(allocation.cast(), layout, false); }
        } else {
            // unreachable allocation - let's free it!
            unsafe { Object::finalize_in_place(obj); };
            unsafe { Cx::Alloc::free(alc, allocation.cast(), layout) };
        }
    }
}

