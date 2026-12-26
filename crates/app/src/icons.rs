use std::collections::HashMap;
use std::sync::LazyLock;

use iced::widget::svg;
use iced::{Color, Element};

const SHAPES: &[(&str, &str)] = &[
    ("play", "F M7 4.5v15l12-7.5z"),
    ("stop", "F M6 6h12v12H6z"),
    ("record", "F M12 5a7 7 0 1 0 0 14a7 7 0 0 0 0-14z"),
    ("undo", "M9 7L4 12l5 5M4 12h10a6 6 0 0 1 6 6"),
    ("redo", "M15 7l5 5-5 5M20 12H10a6 6 0 0 0-6 6"),
    ("plus", "M12 5v14M5 12h14"),
    ("minus", "M5 12h14"),
    ("close", "M6 6l12 12M18 6L6 18"),
    ("search", "M11 5a6 6 0 1 0 0 12a6 6 0 0 0 0-12zM15.5 15.5L20 20"),
    ("folder", "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"),
    ("menu", "M4 7h16M4 12h16M4 17h16"),
    ("metronome", "M9 4h6l4 16H5zM12 15l5-9M7 15h10"),
    ("mixer", "M6 4v8M6 16v4M12 4v3M12 11v9M18 4v10M18 18v2M4 14h4M10 9h4M16 16h4"),
    ("keys", "M4 5h16v14H4zM9.3 13v6M14.6 13v6M8 5v8h2.6V5M13.3 5v8H16V5"),
    ("steps", "M4 5h4v6H4zM10 5h4v6h-4zM16 5h4v6h-4zM4 14h4v6H4zM10 14h4v6h-4zM16 14h4v6h-4z"),
    ("song", "M4 6h9M4 12h16M9 18h11"),
    ("power", "M12 4v8M7.5 7a7 7 0 1 0 9 0"),
    ("up", "M6 15l6-6 6 6"),
    ("down", "M6 9l6 6 6-6"),
    ("left", "M15 6l-6 6 6 6"),
    ("right", "M9 6l6 6-6 6"),
    ("wave", "M3 12h2l2-6 3 13 3-16 3 13 2-4h3"),
    ("plug", "M9 3v5M15 3v5M6 8h12v3a6 6 0 0 1-12 0zM12 17v4"),
    ("gear", "M12 9a3 3 0 1 0 0 6a3 3 0 0 0 0-6zM12 3v3M12 18v3M3 12h3M18 12h3M5.6 5.6l2.2 2.2M16.2 16.2l2.2 2.2M5.6 18.4l2.2-2.2M16.2 7.8l2.2-2.2"),
    ("pencil", "M4 20l1-4L16 5l3 3L8 19z"),
    ("select", "M5 3l6 16 2.5-6.5L20 10z"),
    ("hand", "M8 13V6.5a1.5 1.5 0 0 1 3 0V11M11 11V5a1.5 1.5 0 0 1 3 0v6M14 11V6.5a1.5 1.5 0 0 1 3 0V12M17 10a1.5 1.5 0 0 1 3 0v4.5a6 6 0 0 1-6 6h-1.4a6 6 0 0 1-4.7-2.3L4 14.4a1.5 1.5 0 0 1 2.3-1.9L8 14.5"),
    ("cut", "M6 4l9 12M18 4L9 16M7 21a3 3 0 1 0 0-6a3 3 0 0 0 0 6zM17 21a3 3 0 1 0 0-6a3 3 0 0 0 0 6z"),
    ("launch", "M4 4h7v7H4zM13 13h7v7h-7zM15 4l5 3.5-5 3.5zM4 15l5 3.5-5 3.5z"),
    ("slip", "M4 6v12M20 6v12M8 12h8M10 9l-3 3 3 3M14 9l3 3-3 3"),
    ("cross", "M4 6c6 0 10 12 16 12M4 18c6 0 10-12 16-12"),
    ("window", "M4 5h16v14H4zM4 9h16"),
    ("check", "M5 12l5 5l9 -10"),
    ("star", "M12 3l2.7 5.8l6.3 .8l-4.6 4.4l1.2 6.2l-5.6 -3.1l-5.6 3.1l1.2 -6.2l-4.6 -4.4l6.3 -.8z"),
    ("refresh", "M20 11a8 8 0 1 0-2 6M20 5v6h-6"),
    ("knob", "M12 4a8 8 0 1 0 0 16a8 8 0 0 0 0-16zM12 12L8 7"),
    ("piano", "M3 6h18v12H3zM8 6v7M12 6v7M16 6v7"),
    ("copy", "M9 9h11v11H9zM5 15H4V4h11v1"),
    ("trash", "M5 7h14M10 7V4h4v3M7 7l1 13h8l1-13"),
    ("curve", "M4 19C10 19 9 6 20 5M4 19h0M20 5h0"),
    ("flag", "M6 21V4M6 4h11l-3 4 3 4H6"),
    ("mic", "M12 3a3 3 0 0 0-3 3v5a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3zM6 11a6 6 0 0 0 12 0M12 17v4"),
    ("sidebar", "M4 5h16v14H4zM9 5v14"),
    ("link", "M10 14a4 4 0 0 0 6 0l3-3a4 4 0 0 0-6-6l-1 1M14 10a4 4 0 0 0-6 0l-3 3a4 4 0 0 0 6 6l1-1"),
];

static HANDLES: LazyLock<HashMap<&'static str, svg::Handle>> = LazyLock::new(|| {
    let source = |shape: &str| match shape.strip_prefix("F ") {
        Some(path) => format!("<path d=\"{path}\" fill=\"#fff\"/>"),
        None => format!(
            "<path d=\"{shape}\" fill=\"none\" stroke=\"#fff\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>"
        ),
    };
    let wrap = |shape: &str| {
        format!("<svg xmlns=\"http:{}www.w3.org/2000/svg\" viewBox=\"0 0 24 24\">{}</svg>", "/".repeat(2), source(shape))
    };
    SHAPES.iter().map(|(name, shape)| (*name, svg::Handle::from_memory(wrap(shape).into_bytes()))).collect()
});

pub fn icon<'a, M: 'a>(name: &str, size: f32, color: Color) -> Element<'a, M> {
    let handle = HANDLES.get(name).unwrap_or_else(|| &HANDLES["close"]).clone();
    svg(handle).width(size).height(size).style(move |_, _| svg::Style { color: Some(color) }).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_is_listed_once() {
        assert_eq!(HANDLES.len(), SHAPES.len());
    }
}
