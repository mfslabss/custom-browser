//! The Passwords panel: create or unlock the vault, then find, add, edit, copy and fill
//! logins. Opened with the toolbar's Passwords button (or Ctrl+Shift+K).
//!
//! Turning the master password into a key takes a moment on purpose, so it runs on a
//! short-lived thread and the window never freezes.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use egui::{Button, RichText, TextEdit, Ui};
use servo::WebView;
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

use super::autofill::{self, ReadLogin};
use super::generator::{self, Options};
use super::import;
use super::vault::{self, Entry, KdfParams, Vault, VaultError};
use crate::chrome::Action;
use crate::theme::Tokens;

/// The shortest master password accepted.
const MIN_MASTER: usize = 12;

enum State {
    /// No vault file yet.
    Missing,
    Locked,
    Unlocked(Box<Vault>),
}

/// Work done on a thread.
enum Done {
    Opened(Result<Vault, VaultError>),
    /// The master password change finished; the vault comes back either way.
    Changed(Box<Vault>, Result<(), VaultError>),
}

/// An answer from a script run in the page.
enum PageAnswer {
    Filled(String),
    Read(Result<ReadLogin, &'static str>),
}

/// The login being added or edited.
struct Draft {
    entry: Entry,
    show_password: bool,
}

/// Copying to the system clipboard, and emptying it again later.
struct Clip {
    board: Option<arboard::Clipboard>,
    /// A fingerprint of what was copied (never the secret itself), and when to clear it.
    copied: Option<([u8; 32], Option<Instant>)>,
}

impl Clip {
    fn copy(&mut self, text: &str, clear_after: Option<Duration>) -> Result<(), String> {
        if self.board.is_none() {
            self.board = Some(arboard::Clipboard::new().map_err(|e| e.to_string())?);
        }
        let board = self.board.as_mut().expect("just set");
        let set = board.set();
        // Ask the system not to keep the password in its clipboard history or sync it.
        #[cfg(windows)]
        let set = {
            use arboard::SetExtWindows;
            set.exclude_from_history().exclude_from_cloud()
        };
        #[cfg(target_os = "macos")]
        let set = {
            use arboard::SetExtApple;
            set.exclude_from_history()
        };
        #[cfg(all(unix, not(target_os = "macos")))]
        let set = {
            use arboard::SetExtLinux;
            set.exclude_from_history()
        };
        set.text(text).map_err(|e| e.to_string())?;
        self.copied = Some((fingerprint(text), clear_after.map(|d| Instant::now() + d)));
        Ok(())
    }

    /// Empty the clipboard if it still holds what was copied from here.
    fn clear(&mut self) {
        let Some((print, _)) = self.copied.take() else {
            return;
        };
        if let Some(board) = self.board.as_mut()
            && let Ok(mut current) = board.get_text()
        {
            if fingerprint(&current) == print {
                let _ = board.clear();
            }
            current.zeroize();
        }
    }

    fn due(&self) -> Option<Instant> {
        self.copied.and_then(|(_, due)| due)
    }
}

fn fingerprint(text: &str) -> [u8; 32] {
    Sha256::digest(text.as_bytes()).into()
}

pub struct PasswordPanel {
    pub open: bool,
    path: PathBuf,
    state: State,
    /// The job running on a thread, if any: what it does and where its result arrives.
    busy: Option<(&'static str, Receiver<Done>)>,
    wake: Arc<dyn Fn() + Send + Sync>,
    message: Option<Result<String, String>>,
    master: Zeroizing<String>,
    master_again: Zeroizing<String>,
    new_master: Zeroizing<String>,
    search: String,
    draft: Option<Draft>,
    confirm_delete: Option<u64>,
    generator: Options,
    generated: Zeroizing<String>,
    import_path: String,
    /// A CSV file just imported, which can now be deleted.
    imported: Option<PathBuf>,
    last_used: Instant,
    /// Put the cursor in the master password box on the next frame.
    focus_master: bool,
    clip: Clip,
    page_tx: Sender<PageAnswer>,
    page_rx: Receiver<PageAnswer>,
}

impl PasswordPanel {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let path = vault::vault_path();
        let (page_tx, page_rx) = channel();
        Self {
            open: false,
            state: if path.exists() {
                State::Locked
            } else {
                State::Missing
            },
            path,
            busy: None,
            wake: Arc::new(wake),
            message: None,
            master: Zeroizing::default(),
            master_again: Zeroizing::default(),
            new_master: Zeroizing::default(),
            search: String::new(),
            draft: None,
            confirm_delete: None,
            generator: Options::default(),
            generated: Zeroizing::default(),
            import_path: String::new(),
            imported: None,
            last_used: Instant::now(),
            focus_master: false,
            clip: Clip {
                board: None,
                copied: None,
            },
            page_tx,
            page_rx,
        }
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.message = None;
        if self.open {
            self.last_used = Instant::now();
            self.focus_master = true;
            if matches!(self.state, State::Missing) && self.path.exists() {
                self.state = State::Locked;
            }
        } else {
            self.clear_forms();
        }
    }

    fn clear_forms(&mut self) {
        self.master.zeroize();
        self.master_again.zeroize();
        self.new_master.zeroize();
        self.generated.zeroize();
        self.draft = None;
        self.confirm_delete = None;
    }

    /// Lock the vault: forget the key and every login, and empty the clipboard if it holds
    /// a password from here.
    pub fn lock(&mut self, why: &str) {
        if let State::Unlocked(_) = self.state {
            self.state = State::Locked;
            self.message = Some(Ok(why.to_owned()));
        }
        self.clear_forms();
        self.search.clear();
        self.clip.clear();
    }

    /// Called when the browser closes.
    pub fn shutdown(&mut self) {
        self.lock("");
    }

    fn vault(&mut self) -> Option<&mut Vault> {
        match &mut self.state {
            State::Unlocked(vault) => Some(vault),
            _ => None,
        }
    }

    /// Auto-lock and clipboard clearing. Returns when to call again.
    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        let lock_at = match &self.state {
            State::Unlocked(vault) if vault.settings.auto_lock_minutes > 0 => Some(
                self.last_used
                    + Duration::from_secs(60 * u64::from(vault.settings.auto_lock_minutes)),
            ),
            _ => None,
        };
        if lock_at.is_some_and(|at| now >= at) {
            self.lock("Locked because the passwords were not used for a while.");
            (self.wake)();
        }
        if self.clip.due().is_some_and(|at| now >= at) {
            self.clip.clear();
            if self
                .message
                .as_ref()
                .is_some_and(|m| m.as_ref().is_ok_and(|m| m.contains("copied")))
            {
                self.message = Some(Ok("The clipboard was emptied.".to_owned()));
            }
            (self.wake)();
        }
        let lock_at = match &self.state {
            State::Unlocked(_) => lock_at,
            _ => None,
        };
        [lock_at, self.clip.due()].into_iter().flatten().min()
    }

    fn start(&mut self, label: &'static str, job: impl FnOnce() -> Done + Send + 'static) {
        if self.busy.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let wake = self.wake.clone();
        let spawned = std::thread::Builder::new()
            .name("password-job".to_owned())
            .spawn(move || {
                let _ = tx.send(job());
                wake();
            });
        match spawned {
            Ok(_) => self.busy = Some((label, rx)),
            Err(e) => self.message = Some(Err(format!("cannot start: {e}"))),
        }
    }

    /// Pick up finished jobs and answers from pages. Returns true if anything changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Some((_, rx)) = &self.busy
            && let Ok(done) = rx.try_recv()
        {
            self.busy = None;
            changed = true;
            match done {
                Done::Opened(Ok(vault)) => {
                    self.master.zeroize();
                    self.master_again.zeroize();
                    let created = !self.path.exists();
                    self.state = State::Unlocked(Box::new(vault));
                    self.last_used = Instant::now();
                    self.message = None;
                    if created {
                        self.save("Your vault is ready.");
                    }
                }
                Done::Opened(Err(err)) => {
                    self.master.zeroize();
                    self.focus_master = true;
                    self.message = Some(Err(err.to_string()));
                }
                Done::Changed(vault, result) => {
                    self.master.zeroize();
                    self.new_master.zeroize();
                    self.master_again.zeroize();
                    self.state = State::Unlocked(vault);
                    match result {
                        Ok(()) => self.save("Master password changed."),
                        Err(err) => self.message = Some(Err(err.to_string())),
                    }
                }
            }
        }
        while let Ok(answer) = self.page_rx.try_recv() {
            changed = true;
            match answer {
                PageAnswer::Filled(answer) => {
                    let ok = answer == "filled";
                    let text = autofill::explain(&answer).to_owned();
                    self.message = Some(if ok { Ok(text) } else { Err(text) });
                }
                PageAnswer::Read(Ok(login)) => self.offer_save(login),
                PageAnswer::Read(Err(why)) => self.message = Some(Err(why.to_owned())),
            }
        }
        changed
    }

    /// Open the add form filled in with a login read from the page.
    fn offer_save(&mut self, login: ReadLogin) {
        let Some(vault) = self.vault() else { return };
        if vault.contains(&login.origin, &login.username, &login.password) {
            self.message = Some(Ok("This login is already saved.".to_owned()));
            return;
        }
        // The same username on this site with another password: offer to update it.
        let existing = vault
            .for_origin(&login.origin)
            .into_iter()
            .find(|e| e.username == login.username)
            .cloned();
        let entry = match existing {
            Some(mut entry) => {
                entry.password = (*login.password).clone();
                self.message = Some(Ok("Check the new password, then Save.".to_owned()));
                entry
            }
            None => {
                self.message = Some(Ok("Check the login, then Save.".to_owned()));
                Entry::new(
                    login.origin,
                    login.username,
                    (*login.password).clone(),
                    String::new(),
                )
            }
        };
        self.draft = Some(Draft {
            entry,
            show_password: false,
        });
    }

    fn save(&mut self, done: &str) {
        let Some(vault) = self.vault() else { return };
        self.message = Some(match vault.save() {
            Ok(()) => Ok(done.to_owned()),
            Err(err) => Err(err.to_string()),
        });
    }

    fn copy(&mut self, text: &str, what: &str) {
        let clear = match &self.state {
            State::Unlocked(v) if v.settings.clipboard_clear_seconds > 0 => Some(
                Duration::from_secs(u64::from(v.settings.clipboard_clear_seconds)),
            ),
            _ => None,
        };
        self.message = Some(match self.clip.copy(text, clear) {
            Ok(()) => Ok(match clear {
                Some(d) => format!("{what} copied. The clipboard empties in {} s.", d.as_secs()),
                None => format!("{what} copied."),
            }),
            Err(e) => Err(format!("cannot use the clipboard: {e}")),
        });
        (self.wake)();
    }

    /// Fill a login into the page, after checking the page's origin matches exactly.
    fn fill(&mut self, page: &WebView, id: u64) {
        let Some(vault) = self.vault() else { return };
        let Some(entry) = vault.get(id) else { return };
        let origin = page.url().as_ref().and_then(autofill::origin_of);
        if origin.as_deref() != Some(entry.site.as_str()) {
            self.message = Some(Err(
                "This login is for another site, so it was not filled in.".to_owned(),
            ));
            return;
        }
        let script = autofill::fill_script(&entry.site, &entry.username, &entry.password);
        let tx = self.page_tx.clone();
        let wake = self.wake.clone();
        page.evaluate_javascript(script.as_str(), move |result| {
            let answer = match result {
                Ok(servo::JSValue::String(s)) => s,
                _ => String::new(),
            };
            let _ = tx.send(PageAnswer::Filled(answer));
            wake();
        });
    }

    /// Read the login typed into the page, to save it.
    fn read_page(&mut self, page: &WebView) {
        let tx = self.page_tx.clone();
        let wake = self.wake.clone();
        let expected = page.url().as_ref().and_then(autofill::origin_of);
        page.evaluate_javascript(autofill::read_script(), move |result| {
            let answer = match result {
                Ok(value) => autofill::take_read(value).and_then(|login| {
                    // The page must still be the one the button was pressed on.
                    if Some(&login.origin) == expected.as_ref() {
                        Ok(login)
                    } else {
                        Err(autofill::explain("wrong-origin"))
                    }
                }),
                Err(_) => Err(autofill::explain("")),
            };
            let _ = tx.send(PageAnswer::Read(answer));
            wake();
        });
    }

    fn import(&mut self, path: PathBuf) {
        let result = std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))
            .and_then(import::parse_csv);
        let Some(vault) = self.vault() else { return };
        match result {
            Err(e) => self.message = Some(Err(e)),
            Ok(entries) => {
                let total = entries.len();
                let mut added = 0;
                for entry in entries {
                    if !vault.contains(&entry.site, &entry.username, &entry.password) {
                        vault.add(entry);
                        added += 1;
                    }
                }
                self.imported = Some(path);
                self.import_path.clear();
                self.save(&format!(
                    "Imported {added} logins ({} were already saved). The CSV file is not \
                     encrypted: delete it once you have checked the import.",
                    total - added
                ));
            }
        }
    }

    /// Draw the panel at the right of the window, if it is open. `page` is the selected tab.
    pub fn show(&mut self, ui: &mut Ui, t: &Tokens, page: Option<&WebView>) {
        if !self.open {
            return;
        }
        let frame = crate::theme::egui_style::banner_frame(t)
            .inner_margin(egui::Margin::same(t.spacing.window_padding as i8));
        let response = egui::Panel::right("passwords")
            .frame(frame)
            .default_size(360.0)
            .min_size(280.0)
            .show(ui, |ui| self.contents(ui, t, page));
        // Using the panel keeps the vault unlocked.
        let used = response.response.contains_pointer()
            && ui.input(|i| !i.events.is_empty() || i.pointer.any_down());
        if used {
            self.last_used = Instant::now();
        }
    }

    fn contents(&mut self, ui: &mut Ui, t: &Tokens, page: Option<&WebView>) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Passwords").size(t.font.heading).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Close").clicked() {
                    self.open = false;
                    self.clear_forms();
                }
                if matches!(self.state, State::Unlocked(_))
                    && ui
                        .button("Lock")
                        .on_hover_text(
                            "Forget the passwords until the master password is typed again",
                        )
                        .clicked()
                {
                    self.lock("Locked.");
                }
            });
        });
        if let Some((label, _)) = &self.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(*label);
            });
        } else if let Some(message) = &self.message
            && !message.as_ref().is_ok_and(|m| m.is_empty())
        {
            let (color, text) = match message {
                Ok(text) => (t.color.accent, text),
                Err(text) => (t.color.error, text),
            };
            ui.label(RichText::new(text).color(color));
        }
        ui.separator();
        match self.state {
            State::Missing => self.create_form(ui, t),
            State::Locked => self.unlock_form(ui, t),
            State::Unlocked(_) => self.unlocked(ui, t, page),
        }
    }

    fn weak(t: &Tokens, text: &str) -> RichText {
        RichText::new(text)
            .color(t.color.text_weak)
            .size(t.font.small)
    }

    fn password_field(ui: &mut Ui, text: &mut String, hint: &str) -> egui::Response {
        ui.add(
            TextEdit::singleline(text)
                .password(true)
                .hint_text(hint)
                .desired_width(f32::INFINITY),
        )
    }

    fn create_form(&mut self, ui: &mut Ui, t: &Tokens) {
        ui.label(
            "Keep your logins in an encrypted vault on this computer. Nothing is sent anywhere.",
        );
        ui.label(Self::weak(
            t,
            "Pick a master password you will remember: a few unrelated words work well. \
             It cannot be recovered. If you forget it, the saved passwords are lost.",
        ));
        ui.add_space(t.spacing.item_y);
        Self::password_field(ui, &mut self.master, "Master password");
        let enter = Self::password_field(ui, &mut self.master_again, "Type it again").lost_focus()
            && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let length = self.master.chars().count();
        if length > 0 {
            ui.label(Self::weak(
                t,
                &format!("Strength: {}", generator::strength(&self.master)),
            ));
        }
        let ready = length >= MIN_MASTER && *self.master == *self.master_again;
        if length > 0 && length < MIN_MASTER {
            ui.label(Self::weak(
                t,
                &format!("Use at least {MIN_MASTER} characters."),
            ));
        } else if !self.master_again.is_empty() && *self.master != *self.master_again {
            ui.label(Self::weak(t, "The two passwords are different."));
        }
        let clicked = ui
            .add_enabled(ready && self.busy.is_none(), Button::new("Create vault"))
            .clicked();
        if (clicked || enter) && ready {
            let master = Zeroizing::new((*self.master).clone());
            let path = self.path.clone();
            self.start("Creating the vault…", move || {
                Done::Opened(Vault::create(path, &master, KdfParams::DEFAULT))
            });
        }
    }

    fn unlock_form(&mut self, ui: &mut Ui, t: &Tokens) {
        ui.label("Type your master password to see your logins.");
        let field = Self::password_field(ui, &mut self.master, "Master password");
        if std::mem::take(&mut self.focus_master) {
            field.request_focus();
        }
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let clicked = ui
            .add_enabled(
                !self.master.is_empty() && self.busy.is_none(),
                Button::new("Unlock"),
            )
            .clicked();
        if (clicked || enter) && !self.master.is_empty() && self.busy.is_none() {
            let master = Zeroizing::new((*self.master).clone());
            self.master.zeroize();
            let path = self.path.clone();
            self.start("Unlocking…", move || {
                Done::Opened(Vault::open(path, &master))
            });
        }
        ui.add_space(t.spacing.item_y * 2.0);
        ui.label(Self::weak(
            t,
            &format!(
                "Vault file: {}. Forgot the master password? It cannot be recovered; delete \
                 that file to start again with an empty vault.",
                self.path.display()
            ),
        ));
    }

    fn unlocked(&mut self, ui: &mut Ui, t: &Tokens, page: Option<&WebView>) {
        if self.draft.is_some() {
            self.draft_form(ui, t);
            return;
        }
        // Logins for the page in the selected tab.
        let origin = page.and_then(|p| p.url().as_ref().and_then(autofill::origin_of));
        let mut fill = None;
        let mut copy: Option<(Zeroizing<String>, &'static str)> = None;
        let mut read = false;
        if let (Some(origin), Some(vault)) = (&origin, self.vault()) {
            ui.label(RichText::new(format!("On this page: {origin}")).strong());
            let here = vault.for_origin(origin);
            if here.is_empty() {
                ui.label(Self::weak(t, "No saved logins for this site."));
            }
            for entry in here {
                ui.horizontal(|ui| {
                    let name = if entry.username.is_empty() {
                        "(no username)"
                    } else {
                        &entry.username
                    };
                    ui.label(name);
                    if ui
                        .button("Fill")
                        .on_hover_text("Type this login into the page's login form")
                        .clicked()
                    {
                        fill = Some(entry.id);
                    }
                    if ui.button("Copy password").clicked() {
                        copy = Some((Zeroizing::new(entry.password.clone()), "Password"));
                    }
                });
            }
            read = ui
                .button("Save login from page")
                .on_hover_text("Type your login into the page first, then click here to save it")
                .clicked();
            if origin.starts_with("http:") && !origin.starts_with("http://localhost") {
                ui.label(
                    RichText::new("This page is not secure (http): anyone on the network can see what you type.")
                        .color(t.color.error)
                        .size(t.font.small),
                );
            }
            ui.separator();
        }
        if let (Some(id), Some(page)) = (fill, page) {
            self.last_used = Instant::now();
            self.fill(page, id);
        }
        if let (true, Some(page)) = (read, page) {
            self.last_used = Instant::now();
            self.read_page(page);
        }

        ui.horizontal(|ui| {
            if ui.button("Add").clicked() {
                self.draft = Some(Draft {
                    entry: Entry::new(
                        origin.clone().unwrap_or_default(),
                        String::new(),
                        String::new(),
                        String::new(),
                    ),
                    show_password: false,
                });
            }
            ui.add(
                TextEdit::singleline(&mut self.search)
                    .hint_text("Search")
                    .desired_width(f32::INFINITY),
            );
        });

        let mut edit = None;
        let mut delete = None;
        let confirm = self.confirm_delete;
        let mut ask_delete = None;
        let mut cancel_delete = false;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                let State::Unlocked(vault) = &self.state else {
                    return;
                };
                let found = vault.search(&self.search);
                if found.is_empty() {
                    ui.label(Self::weak(
                        t,
                        if vault.entries.is_empty() {
                            "No logins saved yet. Click Add, or import them in Settings below."
                        } else {
                            "Nothing matches."
                        },
                    ));
                }
                for entry in found {
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(&entry.site).strong());
                        if !entry.username.is_empty() {
                            ui.label(RichText::new(&entry.username).color(t.color.text_weak));
                        }
                        ui.horizontal_wrapped(|ui| {
                            if !entry.username.is_empty() && ui.button("Copy name").clicked() {
                                copy = Some((Zeroizing::new(entry.username.clone()), "Username"));
                            }
                            if ui.button("Copy password").clicked() {
                                copy = Some((Zeroizing::new(entry.password.clone()), "Password"));
                            }
                            if ui.button("Edit").clicked() {
                                edit = Some(entry.id);
                            }
                            if confirm == Some(entry.id) {
                                if ui
                                    .button(RichText::new("Delete for good").color(t.color.error))
                                    .clicked()
                                {
                                    delete = Some(entry.id);
                                }
                                if ui.button("Keep").clicked() {
                                    cancel_delete = true;
                                }
                            } else if ui.button("Delete").clicked() {
                                ask_delete = Some(entry.id);
                            }
                        });
                    });
                }
                ui.add_space(t.spacing.item_y * 2.0);
                egui::CollapsingHeader::new("Password generator")
                    .id_salt("password-generator")
                    .show(ui, |ui| {
                        if let Some(text) = self.generator_ui(ui) {
                            copy = Some((text, "Password"));
                        }
                    });
                egui::CollapsingHeader::new("Settings")
                    .id_salt("password-settings")
                    .show(ui, |ui| self.settings_ui(ui, t));
            });
        if let Some((text, what)) = copy {
            self.last_used = Instant::now();
            self.copy(&text, what);
        }
        if ask_delete.is_some() {
            self.confirm_delete = ask_delete;
        }
        if cancel_delete {
            self.confirm_delete = None;
        }
        if let Some(id) = delete {
            self.confirm_delete = None;
            if let Some(vault) = self.vault() {
                vault.remove(id);
            }
            self.save("Deleted.");
        }
        if let Some(id) = edit
            && let Some(entry) = self.vault().and_then(|v| v.get(id)).cloned()
        {
            self.draft = Some(Draft {
                entry,
                show_password: false,
            });
        }
        // A CSV file dropped on the window while the panel is open is imported.
        let dropped: Vec<PathBuf> = ui.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if let Some(path) = dropped
            .into_iter()
            .find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv")))
        {
            self.import(path);
        }
    }

    /// The generator. Returns a password to copy if Copy was clicked.
    fn generator_ui(&mut self, ui: &mut Ui) -> Option<Zeroizing<String>> {
        let o = &mut self.generator;
        let mut changed = ui
            .add(
                egui::Slider::new(&mut o.length, generator::MIN_LENGTH..=generator::MAX_LENGTH)
                    .text("characters"),
            )
            .changed();
        ui.horizontal_wrapped(|ui| {
            changed |= ui.checkbox(&mut o.upper, "A-Z").changed();
            changed |= ui.checkbox(&mut o.digits, "0-9").changed();
            changed |= ui.checkbox(&mut o.symbols, "!@#").changed();
        });
        if changed || self.generated.is_empty() {
            self.generate();
        }
        ui.label(RichText::new(self.generated.as_str()).monospace());
        let mut copy = None;
        ui.horizontal(|ui| {
            if ui.button("New").clicked() {
                self.generate();
            }
            if ui.button("Copy").clicked() {
                copy = Some(self.generated.clone());
            }
        });
        copy
    }

    fn generate(&mut self) {
        match generator::generate(self.generator) {
            Ok(p) => self.generated = p,
            Err(e) => self.message = Some(Err(e)),
        }
    }

    fn settings_ui(&mut self, ui: &mut Ui, t: &Tokens) {
        let mut changed = false;
        if let State::Unlocked(vault) = &mut self.state {
            let s = &mut vault.settings;
            ui.horizontal(|ui| {
                ui.label("Lock after");
                changed |= ui
                    .add(egui::DragValue::new(&mut s.auto_lock_minutes).range(0..=240))
                    .changed();
                ui.label("minutes unused (0 = never)");
            });
            ui.horizontal(|ui| {
                ui.label("Empty the clipboard after");
                changed |= ui
                    .add(egui::DragValue::new(&mut s.clipboard_clear_seconds).range(0..=600))
                    .changed();
                ui.label("seconds (0 = never)");
            });
        }
        if changed {
            self.save("Settings saved.");
        }

        ui.add_space(t.spacing.item_y);
        ui.label(RichText::new("Change master password").strong());
        Self::password_field(ui, &mut self.master, "Current master password");
        Self::password_field(ui, &mut self.new_master, "New master password");
        Self::password_field(ui, &mut self.master_again, "New one again");
        let new_len = self.new_master.chars().count();
        let ready = !self.master.is_empty()
            && new_len >= MIN_MASTER
            && *self.new_master == *self.master_again;
        if new_len > 0 && new_len < MIN_MASTER {
            ui.label(Self::weak(
                t,
                &format!("Use at least {MIN_MASTER} characters."),
            ));
        }
        if ui
            .add_enabled(ready && self.busy.is_none(), Button::new("Change"))
            .clicked()
            && let State::Unlocked(vault) = std::mem::replace(&mut self.state, State::Locked)
        {
            let current = Zeroizing::new((*self.master).clone());
            let new = Zeroizing::new((*self.new_master).clone());
            self.start("Changing the master password…", move || {
                let mut vault = vault;
                let result = match vault.is_master(&current) {
                    Ok(true) => vault.change_master(&new),
                    Ok(false) => Err(VaultError::WrongPasswordOrDamaged),
                    Err(e) => Err(e),
                };
                Done::Changed(vault, result)
            });
            if self.busy.is_none() {
                // The thread did not start, so the vault is gone: lock instead of losing it.
                self.lock("Locked.");
            }
        }

        ui.add_space(t.spacing.item_y);
        ui.label(RichText::new("Import from another password manager").strong());
        ui.label(Self::weak(
            t,
            "Export a .csv file from Chrome, Edge, Firefox, Bitwarden, 1Password and so on, \
             then drop it on this window, or paste its path here.",
        ));
        ui.horizontal(|ui| {
            let go = ui
                .add_enabled(!self.import_path.trim().is_empty(), Button::new("Import"))
                .clicked();
            ui.add(
                TextEdit::singleline(&mut self.import_path)
                    .hint_text("C:\\Users\\you\\Downloads\\passwords.csv")
                    .desired_width(f32::INFINITY),
            );
            if go {
                // Windows' "Copy as path" puts quotes around the path.
                let path = PathBuf::from(self.import_path.trim().trim_matches('"'));
                self.import(path);
            }
        });
        if let Some(path) = self.imported.clone() {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(RichText::new("Delete the CSV file").color(t.color.error))
                    .on_hover_text(path.display().to_string())
                    .clicked()
                {
                    self.message = Some(match std::fs::remove_file(&path) {
                        Ok(()) => Ok(format!("Deleted {}.", path.display())),
                        Err(e) => Err(format!("cannot delete {}: {e}", path.display())),
                    });
                    self.imported = None;
                }
                if ui.button("Keep it").clicked() {
                    self.imported = None;
                }
            });
        }

        ui.add_space(t.spacing.item_y);
        ui.label(RichText::new("Backup").strong());
        if ui
            .button("Make an encrypted backup")
            .on_hover_text("A copy of the vault file. It opens with the same master password.")
            .clicked()
        {
            self.message = Some(
                vault::backup(&self.path)
                    .map(|p| {
                        format!(
                            "Saved {}. Copy it somewhere safe, such as a USB stick.",
                            p.display()
                        )
                    })
                    .map_err(|e| e.to_string()),
            );
        }
        ui.label(Self::weak(
            t,
            &format!("Vault file: {}", self.path.display()),
        ));
    }

    fn draft_form(&mut self, ui: &mut Ui, t: &Tokens) {
        let Some(draft) = &mut self.draft else { return };
        let editing = draft.entry.id != 0;
        ui.label(
            RichText::new(if editing { "Edit login" } else { "New login" })
                .size(t.font.heading)
                .strong(),
        );
        let wide = |ui: &mut Ui, text: &mut String, hint: &str| {
            ui.add(
                TextEdit::singleline(text)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY),
            );
        };
        ui.label("Site");
        wide(ui, &mut draft.entry.site, "example.com");
        ui.label(Self::weak(
            t,
            "Logins are only offered on pages with exactly this address (scheme, name and port).",
        ));
        ui.label("Username or email");
        wide(ui, &mut draft.entry.username, "");
        ui.label("Password");
        ui.add(
            TextEdit::singleline(&mut draft.entry.password)
                .password(!draft.show_password)
                .desired_width(f32::INFINITY),
        );
        let mut generate = false;
        ui.horizontal(|ui| {
            ui.checkbox(&mut draft.show_password, "Show");
            generate = ui
                .button("Generate")
                .on_hover_text("Replace it with a new strong password (see Password generator)")
                .clicked();
        });
        ui.label("Notes");
        ui.add(
            TextEdit::multiline(&mut draft.entry.notes)
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        );
        let ready = !draft.entry.site.trim().is_empty() && !draft.entry.password.is_empty();
        let (mut save, mut cancel) = (false, false);
        ui.horizontal(|ui| {
            save = ui.add_enabled(ready, Button::new("Save")).clicked();
            cancel = ui.button("Cancel").clicked();
        });
        if !ready {
            ui.label(Self::weak(t, "A site and a password are needed."));
        }
        if generate {
            match generator::generate(self.generator) {
                Ok(p) => {
                    if let Some(d) = &mut self.draft {
                        d.entry.password = (*p).clone();
                    }
                }
                Err(e) => self.message = Some(Err(e)),
            }
        }
        if cancel {
            self.draft = None;
        }
        if save && let Some(mut draft) = self.draft.take() {
            draft.entry.site = autofill::site_from_input(&draft.entry.site);
            let entry = std::mem::take(&mut draft.entry);
            if let Some(vault) = self.vault() {
                if entry.id == 0 {
                    vault.add(entry);
                } else {
                    vault.update(entry);
                }
            }
            self.save("Saved.");
        }
    }
}

/// The toolbar's Passwords button. Returns the action to take when it is clicked.
pub fn toolbar_button(ui: &mut Ui, t: &Tokens, open: bool) -> Option<Action> {
    let cmd = if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    };
    let icon = crate::theme::icons::Icon::Passwords;
    crate::chrome::icon_button(ui, t, icon, t.size.nav_button, open, true)
        .on_hover_text(format!("Passwords: your saved logins ({cmd}+Shift+K)"))
        .clicked()
        .then_some(Action::TogglePasswords)
}
