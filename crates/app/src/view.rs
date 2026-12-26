use iced::widget::{button, column, container, mouse_area, opaque, row, space, stack};
use iced::{Alignment, Element, Length, Theme};

use crate::app::App;
use crate::drag::{Carried, Spot};
use crate::icons::icon;
use crate::kit::{Splitter, TEXT, icon_button, label};
use crate::message::{Dock, Message};
use crate::theme::{self, Look, colors};

impl App {
    fn dock_tabs(&self) -> Element<'_, Message> {
        let c = colors();
        let tab = |symbol: &str, name: &'static str, dock: Dock| {
            let on = self.dock == dock;
            let color = if on { c.accent } else if self.is_detached(dock) { c.midi } else { c.muted };
            let content = row![icon(symbol, 14.0, color), label(name, TEXT, if on { c.text } else { c.soft })]
                .spacing(7)
                .align_y(Alignment::Center);
            button(content)
                .padding([5, 12])
                .style(theme::button_style(if on { Look::On } else { Look::Plain }))
                .on_press(Message::Dock(dock))
        };
        let tabs = row![
            tab("steps", "Rack", Dock::Rack),
            tab("keys", "Notes", Dock::Notes),
            tab("mixer", "Mixer", Dock::Mixer),
            tab("knob", "Device", Dock::Device),
            tab("curve", "Motion", Dock::Motion),
            tab("wave", "Analysis", Dock::Analysis),
        ]
        .push(space::horizontal())
        .push(icon_button("window", "Open this page in its own window", Look::Plain, Some(Message::Detach(self.dock))))
        .spacing(4);
        container(tabs).padding([5, 8]).width(Length::Fill).style(theme::panel).into()
    }

    fn toast_view(&self) -> Element<'_, Message> {
        let c = colors();
        let list = self.toasts.iter().map(|toast| {
            let color = if toast.is_error { c.danger } else { c.accent };
            let style = move |theme: &Theme| container::Style { border: theme::border(color, 6.0), ..theme::popup(theme) };
            container(label(&toast.text, TEXT, c.text)).padding([8, 12]).max_width(460).style(style).into()
        });
        let list = column(list).spacing(8).align_x(Alignment::End);
        container(list).align_right(Length::Fill).align_bottom(Length::Fill).padding([36, 14]).into()
    }

    fn page(&self, page: Dock) -> Element<'_, Message> {
        match page {
            Dock::Rack => self.rack_view(),
            Dock::Notes => self.notes_view(),
            Dock::Mixer => self.mixer_view(),
            Dock::Device => self.drop_zone(Spot::Device, self.device_view()),
            Dock::Motion => self.motion_view(),
            Dock::Analysis => self.analysis_view(),
        }
    }

    pub fn page_window(&self, page: Dock, is_current: bool) -> Element<'_, Message> {
        let body = container(self.page(page)).padding([6, 0]).width(Length::Fill).height(Length::Fill).clip(true).style(theme::panel);
        self.with_layers(body.into(), is_current)
    }

    pub fn view(&self) -> Element<'_, Message> {
        self.main_window(true)
    }

    pub fn main_window(&self, is_current: bool) -> Element<'_, Message> {
        let dock = self.page(self.dock);
        let splitter = iced::widget::canvas::Canvas::new(Splitter { height: self.dock_height }).width(Length::Fill).height(4);
        let dock = container(column![self.dock_tabs(), container(dock).height(Length::Fill)])
            .height(self.dock_height)
            .width(Length::Fill)
            .clip(true)
            .style(theme::panel);
        let center = column![container(self.song_view()).height(Length::Fill).style(theme::panel), splitter, dock];
        let mut middle = row![];
        if self.browser_open {
            middle = middle.push(self.browser_view()).push(container(space::vertical()).width(1).height(Length::Fill).style(|_: &Theme| {
                container::Style { background: Some(colors().line.into()), ..container::Style::default() }
            }));
        }
        let middle = middle.push(center).height(Length::Fill);
        let strip = self.record.then(|| self.record_strip());
        let page = column![self.top_bar()].extend(strip).push(middle).push(self.status_bar());
        self.with_layers(page.into(), is_current)
    }

    fn with_layers<'a>(&'a self, page: Element<'a, Message>, is_current: bool) -> Element<'a, Message> {
        let mut layers = stack![page];
        if !self.toasts.is_empty() {
            layers = layers.push(self.toast_view());
        }
        if let Some(dialog) = &self.dialog {
            let shade = mouse_area(container(space::horizontal()).width(Length::Fill).height(Length::Fill).style(theme::shade));
            layers = layers.push(opaque(shade));
            if is_current {
                layers = layers.push(container(opaque(self.dialog_view(dialog))).center(Length::Fill));
            }
        }
        if let Some((popup, at)) = self.popup.as_ref().filter(|_| is_current) {
            layers = layers.push(self.popup_view(popup, *at));
        }
        if let Some((_, name)) = &self.dragged {
            layers = layers.push(Element::new(Carried(name.clone())));
        }
        layers.into()
    }
}
