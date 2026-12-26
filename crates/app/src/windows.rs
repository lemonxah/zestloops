use iced::{Element, Size, Task, window};
use serde::{Deserialize, Serialize};

use crate::NAME;
use crate::app::{App, Focus};
use crate::message::{After, Dock, Message};

const SMALLEST: Size = Size::new(520.0, 260.0);
const FIRST: Size = Size::new(1100.0, 520.0);
const TABS: f32 = 26.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PageSize {
    pub page: Dock,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct PageWindow {
    pub id: window::Id,
    pub page: Dock,
    pub size: Size,
}

#[derive(Debug, Default)]
pub struct Windows {
    pub main: Option<window::Id>,
    pub current: Option<window::Id>,
    pub pages: Vec<PageWindow>,
}

fn window_settings(size: Size, smallest: Size) -> window::Settings {
    window::Settings {
        size,
        min_size: Some(smallest),
        exit_on_close_request: false,
        platform_specific: window::settings::PlatformSpecific { application_id: "zeststepper".into(), ..Default::default() },
        ..Default::default()
    }
}

impl App {
    pub fn open_windows(&mut self) -> Task<Message> {
        let (id, main) = window::open(window_settings(self.size, Size::new(960.0, 600.0)));
        self.windows.main = Some(id);
        let pages = std::mem::take(&mut self.settings.pages);
        let pages: Vec<_> = pages.into_iter().map(|p| self.open_page_window(p.page, Size::new(p.width, p.height))).collect();
        self.leave_detached();
        Task::batch([main.discard(), Task::batch(pages)])
    }

    fn leave_detached(&mut self) {
        if self.is_detached(self.dock)
            && let Some(other) = Dock::ALL.into_iter().find(|d| !self.is_detached(*d))
        {
            self.dock = other;
        }
    }

    fn open_page_window(&mut self, page: Dock, size: Size) -> Task<Message> {
        if self.is_detached(page) {
            return Task::none();
        }
        let size = Size::new(size.width.max(SMALLEST.width), size.height.max(SMALLEST.height));
        let (id, opened) = window::open(window_settings(size, SMALLEST));
        self.windows.pages.push(PageWindow { id, page, size });
        self.keep_pages();
        opened.discard()
    }

    fn keep_pages(&mut self) {
        let size = |w: &PageWindow| PageSize { page: w.page, width: w.size.width, height: w.size.height };
        self.settings.pages = self.windows.pages.iter().map(size).collect();
        self.settings_changed();
    }

    pub fn is_detached(&self, page: Dock) -> bool {
        self.windows.pages.iter().any(|w| w.page == page)
    }

    pub fn shows(&self, page: Dock) -> bool {
        self.dock == page || self.is_detached(page)
    }

    pub fn show_page(&mut self, page: Dock) {
        if !self.is_detached(page) {
            self.dock = page;
        }
    }

    pub fn choose_page(&mut self, page: Dock) -> Task<Message> {
        self.show_page(page);
        if page == Dock::Notes {
            self.focus = Focus::Notes;
            if self.notes.shown != Some((self.pattern, self.channel)) {
                self.show_notes();
            }
        }
        let window = self.windows.pages.iter().find(|w| w.page == page);
        window.map_or_else(Task::none, |w| window::gain_focus(w.id))
    }

    pub fn detach(&mut self, page: Dock) -> Task<Message> {
        let task = self.open_page_window(page, FIRST);
        self.leave_detached();
        task
    }

    pub fn close_window(&mut self, id: window::Id) -> Task<Message> {
        let Some(at) = self.windows.pages.iter().position(|w| w.id == id) else {
            self.windows.current = self.windows.main;
            return self.unless_unsaved(After::Close);
        };
        let window = self.windows.pages.remove(at);
        self.dock = window.page;
        if self.windows.current == Some(id) {
            self.windows.current = self.windows.main;
            self.popup = None;
        }
        self.keep_pages();
        window::close(id)
    }

    pub fn resized(&mut self, id: window::Id, size: Size) {
        match self.windows.pages.iter_mut().find(|w| w.id == id) {
            Some(window) => {
                window.size = size;
                if let Some(kept) = self.settings.pages.iter_mut().find(|p| p.page == window.page) {
                    (kept.width, kept.height) = (size.width, size.height);
                }
            }
            None => self.size = size,
        }
    }

    pub fn page_width(&self, page: Dock) -> f32 {
        let window = self.windows.pages.iter().find(|w| w.page == page);
        window.map_or_else(|| self.main_width(), |w| w.size.width / self.settings.scale)
    }

    pub fn page_height(&self, page: Dock) -> f32 {
        let window = self.windows.pages.iter().find(|w| w.page == page);
        window.map_or(self.dock_height, |w| w.size.height / self.settings.scale + TABS)
    }

    fn is_current(&self, id: Option<window::Id>) -> bool {
        self.windows.current.or(self.windows.main) == id
    }

    pub fn current_size(&self) -> Size {
        let window = self.windows.pages.iter().find(|w| Some(w.id) == self.windows.current);
        let size = window.map_or(self.size, |w| w.size);
        Size::new(size.width / self.settings.scale, size.height / self.settings.scale)
    }

    pub fn window_title(&self, id: window::Id) -> String {
        match self.windows.pages.iter().find(|w| w.id == id) {
            Some(window) => format!("{} - {} - {NAME}", window.page.name(), self.project_name()),
            None => self.title(),
        }
    }

    pub fn window_view(&self, id: window::Id) -> Element<'_, Message> {
        let view = match self.windows.pages.iter().find(|w| w.id == id) {
            Some(window) => self.page_window(window.page, self.is_current(Some(id))),
            None => self.main_window(self.is_current(self.windows.main)),
        };
        view.map(move |message| Message::InWindow(id, Box::new(message)))
    }
}
