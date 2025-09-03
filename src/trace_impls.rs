use crate::trace::Tracer;
use std::ptr::NonNull;
use std::alloc::Layout;

use crate::{Object, trace::Trace};

macro_rules! impl_trivial {
    ($($ty:path)*) => {
        $(
        unsafe impl<P> Trace<P> for $ty {
            fn trace(&self, _tr: &mut Tracer<P>) {
                
            }
        }

        unsafe impl<P> Object<P> for $ty {
            unsafe fn fatten(this: NonNull<()>) -> NonNull<Self> {
                this.cast()
            }

            fn actual_layout(&self) -> Layout {
                Layout::for_value(self)
            }
        })*
    };
}


impl_trivial!(bool);
impl_trivial!(u8 u16 u32 u64 usize);
impl_trivial!(i8 i16 i32 i64 isize);
impl_trivial!(String);


macro_rules! impl_deref {
    ($($ty:path)*) => {
        $(
        unsafe impl<P, T: Trace<P> + ?Sized> Trace<P> for $ty {
            fn trace(&self, tr: &mut Tracer<P>) {
                let der = std::ops::Deref::deref(self);
                der.trace(tr)
            }
        }
        )*
    };
}

impl_deref!(Box<T> std::rc::Rc<T> std::sync::Arc<T>);

macro_rules! impl_tuple_single {
    ($(#[$meta:meta])* $($t:ident)*) => {
        $(#[$meta])*
        unsafe impl<Ptr, $($t: Trace<Ptr>),*> Trace<Ptr> for ($($t,)*) {
            fn trace(&self, tr: &mut Tracer<Ptr>) {
                #[allow(non_snake_case)]
                let ($($t,)*) = self;
                $($t.trace(tr);)*
            }
        }
    };
}

impl_tuple_single!(#[diagnostic::do_not_recommend] A B C D E F G H I J K);
impl_tuple_single!(#[diagnostic::do_not_recommend] A B C D E F G H I J);
impl_tuple_single!(#[diagnostic::do_not_recommend] A B C D E F G H I);
impl_tuple_single!(#[diagnostic::do_not_recommend] A B C D E F G H);
impl_tuple_single!(#[diagnostic::do_not_recommend] A B C D E F G);
impl_tuple_single!(#[diagnostic::do_not_recommend] A B C D E F);
impl_tuple_single!(#[diagnostic::do_not_recommend] A B C D E);
impl_tuple_single!(A B C D);
impl_tuple_single!(A B C);
impl_tuple_single!(A B);
impl_tuple_single!(#[diagnostic::do_not_recommend] A);
impl_tuple_single!(#[diagnostic::do_not_recommend] #[allow(unused)]);

macro_rules! impl_iter_single {
    ($($ty:ty)*) => {
        $(
        unsafe impl<P, T: Trace<P>> Trace<P> for $ty 
        {
            fn trace(&self, tr: &mut Tracer<P>) {
                for item in self {
                    item.trace(tr)
                }
            }
        }
        )*
    };
}

impl_iter_single!(Vec<T> std::collections::VecDeque<T> [T]);
impl_iter_single!(std::collections::HashSet<T> std::collections::BTreeSet<T>);
