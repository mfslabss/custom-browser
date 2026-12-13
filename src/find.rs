//! Find in page (Ctrl+F, or Cmd+F on a Mac).
//!
//! Servo 0.9 has no find-in-page feature of its own, so this asks the page itself: a small
//! script (run with `WebView::evaluate_javascript`) walks the page's text, picks the n-th
//! match and shows it with the page's own text selection, scrolled into view. Nothing is
//! added to the page, so there is nothing to clean up but the selection, and the browser
//! gains no new dependency.
//!
//! Limits: a match must sit inside one piece of text (a word split by a link or bold tag
//! in the middle is not found), and pages inside frames are not searched.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use egui::{Key, TextEdit, Ui};
use servo::{JSValue, WebView};

use crate::theme::Tokens;

/// The script. `Q` is the search text (as a JSON string), `D` the way to step: 1 for the
/// next match, -1 for the previous, 0 for the first one (the text just changed), and
/// `CLEAR` removes the highlight. Answers "index/total", or "0/0".
const SCRIPT: &str = r#"(function () {
  var q = __Q__, dir = __D__;
  var sel = window.getSelection();
  var S = window.__cbFind || (window.__cbFind = { q: "", i: -1 });
  if (!q) { if (sel) sel.removeAllRanges(); S.q = ""; S.i = -1; return "0/0"; }
  var needle = q.toLowerCase(), ranges = [];
  var walker = document.createTreeWalker(document.body || document.documentElement, 4, {
    acceptNode: function (n) {
      var p = n.parentElement;
      if (!p || /^(SCRIPT|STYLE|NOSCRIPT|TEXTAREA|TITLE)$/.test(p.tagName)) return 2;
      return p.getClientRects().length ? 1 : 2;
    }
  });
  var node;
  while ((node = walker.nextNode()) && ranges.length < 5000) {
    var text = node.nodeValue.toLowerCase(), at = 0;
    while ((at = text.indexOf(needle, at)) !== -1 && ranges.length < 5000) {
      var r = document.createRange();
      r.setStart(node, at); r.setEnd(node, at + needle.length);
      ranges.push(r); at += needle.length;
    }
  }
  if (!ranges.length) { if (sel) sel.removeAllRanges(); S.q = q; S.i = -1; return "0/0"; }
  var i = (S.q === q && dir !== 0) ? S.i + dir : 0;
  i = ((i % ranges.length) + ranges.length) % ranges.length;
  S.q = q; S.i = i;
  sel.removeAllRanges(); sel.addRange(ranges[i]);
  var el = ranges[i].startContainer.parentElement;
  if (el && el.scrollIntoView) el.scrollIntoView({ block: "center", inline: "nearest" });
  return (i + 1) + "/" + ranges.length;
})()"#;

/// Which match to go to.
#[derive(Clone, Copy)]
enum Step {
    First,
    Next,
    Previous,
}

/// The find bar and what it last found.
pub struct FindBar {
    pub open: bool,
    query: String,
    /// Put the keyboard in the text box on the next frame.
    focus: bool,
    /// "3/12" for the last search, or `None` before one has been answered.
    result: Option<String>,
    tx: Sender<String>,
    rx: Receiver<String>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl FindBar {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (tx, rx) = channel();
        Self {
            open: false,
            query: String::new(),
            focus: false,
            result: None,
            tx,
            rx,
            wake: Arc::new(wake),
        }
    }

    /// Ctrl+F: show the bar with the keyboard in it (selecting what was typed before).
    pub fn show_and_focus(&mut self) {
        self.open = true;
        self.focus = true;
    }

    /// Take the answers that came back from the page. True when the bar changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(answer) = self.rx.try_recv() {
            self.result = Some(answer);
            changed = true;
        }
        changed
    }

    fn run(&self, page: &WebView, step: Step, clear: bool) {
        let query = if clear { "" } else { self.query.as_str() };
        let dir = match step {
            Step::First => 0,
            Step::Next => 1,
            Step::Previous => -1,
        };
        let script = SCRIPT
            .replace("__Q__", &serde_json::to_string(query).unwrap_or_default())
            .replace("__D__", &dir.to_string());
        let tx = self.tx.clone();
        let wake = self.wake.clone();
        page.evaluate_javascript(script.as_str(), move |result| {
            if let Ok(JSValue::String(answer)) = result {
                let _ = tx.send(answer);
                wake();
            }
        });
    }

    fn close(&mut self, page: &WebView) {
        self.run(page, Step::First, true);
        self.open = false;
        self.result = None;
    }

    /// Draw the bar under the toolbar. Returns its rectangle when it is showing.
    pub fn show(&mut self, ui: &mut Ui, t: &Tokens, page: Option<&WebView>) -> Option<egui::Rect> {
        if !self.open {
            return None;
        }
        let page = page?;
        let mut close = false;
        let mut step = None;
        let mut changed = false;
        let panel = egui::Panel::top("find")
            .frame(crate::theme::egui_style::toolbar_frame(t))
            .resizable(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let id = egui::Id::unique("find-box");
                    let edit = TextEdit::singleline(&mut self.query)
                        .id(id)
                        .hint_text("Find in page")
                        .desired_width(220.0)
                        .show(ui);
                    if std::mem::take(&mut self.focus) {
                        ui.memory_mut(|m| m.request_focus(id));
                        // Select what was there, so typing replaces it.
                        if let Some(mut state) = TextEdit::load_state(ui.ctx(), id) {
                            state
                                .cursor
                                .set_char_range(Some(egui::text::CCursorRange::two(
                                    egui::text::CCursor::new(0),
                                    egui::text::CCursor::new(self.query.chars().count()),
                                )));
                            state.store(ui.ctx(), id);
                        }
                    }
                    changed = edit.response.changed();
                    let (enter, escape, shift) = ui.input(|i| {
                        (
                            i.key_pressed(Key::Enter),
                            i.key_pressed(Key::Escape),
                            i.modifiers.shift,
                        )
                    });
                    if edit.response.has_focus() || edit.response.lost_focus() {
                        if enter {
                            step = Some(if shift { Step::Previous } else { Step::Next });
                            // Enter makes egui drop focus; keep typing possible.
                            ui.memory_mut(|m| m.request_focus(id));
                        }
                        if escape {
                            close = true;
                        }
                    }
                    if ui.button("Previous").clicked() {
                        step = Some(Step::Previous);
                    }
                    if ui.button("Next").clicked() {
                        step = Some(Step::Next);
                    }
                    if !self.query.is_empty() {
                        let text = match self.result.as_deref() {
                            Some("0/0") => "No matches".to_owned(),
                            Some(r) => r.to_owned(),
                            None => String::new(),
                        };
                        ui.label(text);
                    }
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            });
        if close {
            self.close(page);
        } else if changed {
            self.run(page, Step::First, false);
        } else if let Some(step) = step
            && !self.query.is_empty()
        {
            self.run(page, step, false);
        }
        Some(panel.response.rect)
    }
}

#[cfg(test)]
mod tests {
    use super::SCRIPT;

    #[test]
    fn script_has_both_placeholders_once() {
        assert_eq!(SCRIPT.matches("__Q__").count(), 1);
        assert_eq!(SCRIPT.matches("__D__").count(), 1);
    }
}
