use std::cell::{Cell, RefCell};
use std::hash::{DefaultHasher, Hash, Hasher};

use iced::widget::canvas::{Cache, Frame, Geometry};
use iced::{Renderer, Size};

#[derive(Default)]
pub struct Layers {
    caches: RefCell<Vec<Cache>>,
    key: Cell<u64>,
}

impl Layers {
    pub fn draw(&self, key: u64, renderer: &Renderer, size: Size, steps: &[&dyn Fn(&mut Frame)]) -> Vec<Geometry> {
        let mut caches = self.caches.borrow_mut();
        caches.resize_with(steps.len(), Cache::default);
        if self.key.replace(key) != key {
            caches.iter().for_each(Cache::clear);
        }
        caches.iter().zip(steps).map(|(cache, step)| cache.draw(renderer, size, step)).collect()
    }
}

pub fn fingerprint(parts: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    (crate::theme::version(), parts).hash(&mut hasher);
    hasher.finish()
}
