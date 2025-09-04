use crate::{trace::{Trace, TraceResInner, Tracer}, Context, GcAllocator, Object, Pointer};



/// Run garbage collection - I'm not sure about the safety invariants
pub unsafe fn collect<Cx: Context>(cx: &mut Cx) {
    let mut tracer = Tracer {
        buffer: vec![],
    };

    // mark just the roots
    let base = cx.root_base();
    for root in unsafe { base.iter() } {
        // Safety: If the root is on the root list, then it's been initialized
        let ptr = unsafe { (*root).p.assume_init_ref() };

        let Some(obj) = ptr.get_obj() else { continue; };

        let layout = unsafe { obj.as_ref().actual_layout() };

        unsafe { Cx::Alloc::set_mark(obj.cast(), layout, true) };

        unsafe { obj.as_ref().trace(&mut tracer) };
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

                    let Some(obj) = ptr.get_obj() else { continue; };

                    // Safety: ptr is rooted, so the allocation is valid
                    let layout = unsafe { obj.as_ref().actual_layout() };

                    // Safety: ptr is rooted, so the allocation is valid
                    // I'm not sure if using the `actual_layout` is correct here
                    let marked = unsafe { Cx::Alloc::get_mark(obj.cast(), layout) };

                    if marked { continue; }

                    // eprintln!("marking: {obj:p}");
                    unsafe { Cx::Alloc::set_mark(obj.cast(), layout, true) };

                    unsafe { Trace::trace(obj.as_ref(), &mut tracer) };
                }
            },
            TraceResInner::Abort => todo!("abort garbage collection"),
            TraceResInner::Single(ptr) => {
                let Some(obj) = ptr.get_obj() else { continue; };

                // Safety: ptr is rooted, so the allocation is valid
                let layout = unsafe { obj.as_ref().actual_layout() };

                // Safety: ptr is rooted, so the allocation is valid
                // I'm not sure if using the `actual_layout` is correct here
                let marked = unsafe { Cx::Alloc::get_mark(obj.cast(), layout) };

                if marked { continue; }

                // eprintln!("marking: {obj:p}");
                unsafe { Cx::Alloc::set_mark(obj.cast(), layout, true) };

                unsafe { Trace::trace(obj.as_ref(), &mut tracer) };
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
            unsafe { std::ptr::drop_in_place(obj.as_ptr()) };
            unsafe { Cx::Alloc::free(allocation.cast(), layout) };
        }
    }
}

