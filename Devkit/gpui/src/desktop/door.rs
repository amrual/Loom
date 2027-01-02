use std::{cell::Cell, thread::LocalKey};

thread_local! {
    static IS_PAGE: Cell<bool> = const { Cell::new(false) };
}

pub struct Door<T>([Cell<Option<T>>; 2]);

impl<T> Door<T> {
    pub const fn new() -> Self {
        Self([const { Cell::new(None) }; 2])
    }
}

pub trait Doors<T> {
    fn get(&'static self) -> Option<T>;
    fn set(&'static self, hooks: Option<T>);
}

impl<T: Copy> Doors<T> for LocalKey<Door<T>> {
    fn get(&'static self) -> Option<T> {
        self.with(|door| door.0[usize::from(IS_PAGE.get())].get())
    }

    fn set(&'static self, hooks: Option<T>) {
        self.with(|door| door.0[usize::from(IS_PAGE.get())].set(hooks));
    }
}

pub(super) fn leads_to_page() -> bool {
    IS_PAGE.get()
}

pub fn lead_to_page(is_page: bool) -> bool {
    IS_PAGE.replace(is_page)
}
