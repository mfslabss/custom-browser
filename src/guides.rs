//! Links to outside guides, shown in the Theme editor panel.
//!
//! The browser can only style its own window. The mouse pointer belongs to the operating
//! system, so changing it for every app is done in the system's settings; these guides
//! explain how. Clicking a link opens it in a new tab of this browser (see
//! `open_links_in_tabs` in `main.rs`).

use egui::{RichText, Ui};

/// One guide: the link text, the address, and a line on what it covers.
pub struct Guide {
    pub title: &'static str,
    pub url: &'static str,
    pub about: &'static str,
}

/// Official guides for changing the system mouse pointer, Windows first.
pub const CURSOR_GUIDES: [Guide; 2] = [
    Guide {
        title: "Windows: Change mouse settings (Microsoft)",
        url: "https://support.microsoft.com/en-us/windows/hardware/input-devices/change-mouse-settings",
        about: "Windows 11 and 10. See \"Change how the mouse pointer looks\": pointer style \
                and size in Settings, and in Mouse Properties > Pointers you can pick a \
                scheme or use Browse to choose your own cursor files (.cur or .ani).",
    },
    Guide {
        title: "Mac: Make the pointer easier to see (Apple)",
        url: "https://support.apple.com/guide/mac-help/mchlp2920/mac",
        about: "System Settings > Accessibility > Display > Pointer: pointer size, outline \
                and fill colour, and shake to find it. macOS has no built-in way to use \
                your own cursor pictures.",
    },
];

/// The "Guides" section of the Theme panel. Links open in a new tab.
pub fn section(ui: &mut Ui) {
    egui::CollapsingHeader::new(RichText::new("Guides").strong().size(16.0))
        .id_salt("guides")
        .default_open(true)
        .show(ui, |ui| {
            ui.weak(
                "The mouse pointer belongs to your computer, not the browser. These \
                 official guides show how to change it everywhere.",
            );
            for guide in &CURSOR_GUIDES {
                ui.add_space(6.0);
                ui.hyperlink_to(guide.title, guide.url)
                    .on_hover_text(guide.url);
                ui.indent(guide.url, |ui| {
                    ui.weak(guide.about);
                });
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guide_links_are_https_urls() {
        for guide in &CURSOR_GUIDES {
            let url = url::Url::parse(guide.url).unwrap();
            assert_eq!(url.scheme(), "https");
        }
    }
}
