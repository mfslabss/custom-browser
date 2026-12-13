//! Plugins, stage 3: the Plugins panel (see `docs/plugins.md`).
//!
//! A side panel, opened with the toolbar's Plugins button (or Ctrl+Shift+P), that lists the
//! catalog with Install, Use, Update and Remove buttons. It is drawn with the theme's
//! tokens like the rest of the toolbar.
//!
//! Reading the catalog and installing can mean a download, so each click runs its job on a
//! short-lived thread that ends as soon as the job is done; the window never freezes and
//! nothing keeps running in the background. When the panel is closed it does nothing.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use egui::{Button, RichText, Ui};

use crate::catalog::{self, Catalog, Entry};
use crate::chrome::Action;
use crate::plugins::{self, Active, Kind, Pack};
use crate::theme::Tokens;

/// What was read from disk (and the catalog) after the last job.
struct Snapshot {
    source: String,
    catalog: Result<Catalog, String>,
    installed: Vec<Result<Pack, String>>,
    active: Active,
}

impl Snapshot {
    fn read(dir: &std::path::Path) -> Self {
        let source = catalog::catalog_source();
        Self {
            catalog: catalog::load(&source),
            source,
            installed: plugins::list(dir),
            active: Active::load(dir),
        }
    }

    fn installed(&self, id: &str) -> Option<&Pack> {
        self.installed.iter().flatten().find(|p| p.id == id)
    }
}

enum Job {
    Refresh,
    Install(Entry),
    Use(String),
    Remove(String),
    /// Turn a backdrop pack off (themes and search engines are switched, not turned off).
    TurnOff(String),
    UpdateAll,
}

struct Done {
    snapshot: Snapshot,
    message: Option<Result<String, String>>,
    /// A search pack was turned on, so the browser should reload its search settings.
    search_changed: bool,
}

/// Files the jobs work on, found once when the browser starts.
#[derive(Clone)]
struct Paths {
    plugins: PathBuf,
    theme: PathBuf,
    search: PathBuf,
}

pub struct PluginPanel {
    pub open: bool,
    paths: Paths,
    snapshot: Option<Snapshot>,
    message: Option<Result<String, String>>,
    /// The job that is running, if any: what it is doing and where its result arrives.
    running: Option<(String, Receiver<Done>)>,
    /// Called from the job's thread when it is done, to wake the window.
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl PluginPanel {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            open: false,
            paths: Paths {
                plugins: plugins::plugins_dir(),
                theme: crate::theme::tokens_path(),
                search: crate::search::settings_path(),
            },
            snapshot: None,
            message: None,
            running: None,
            wake: Arc::new(wake),
        }
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
        if self.open {
            self.message = None;
            self.start(Job::Refresh);
        }
    }

    fn start(&mut self, job: Job) {
        if self.running.is_some() {
            return;
        }
        let label = match &job {
            Job::Refresh => "Reading the catalog…".to_owned(),
            Job::Install(e) => format!("Installing {}…", e.name),
            Job::Use(id) => format!("Turning on {id}…"),
            Job::Remove(id) => format!("Removing {id}…"),
            Job::TurnOff(id) => format!("Turning off {id}…"),
            Job::UpdateAll => "Updating…".to_owned(),
        };
        let (tx, rx) = channel();
        let paths = self.paths.clone();
        let wake = self.wake.clone();
        let spawned = std::thread::Builder::new()
            .name("plugin-job".to_owned())
            .spawn(move || {
                let _ = tx.send(run(job, &paths));
                wake();
            });
        match spawned {
            Ok(_) => self.running = Some((label, rx)),
            Err(e) => self.message = Some(Err(format!("cannot start: {e}"))),
        }
    }

    /// Pick up the result of a finished job. Returns true if a search pack was turned on.
    pub fn poll(&mut self) -> bool {
        let Some((_, rx)) = &self.running else {
            return false;
        };
        let Ok(done) = rx.try_recv() else {
            return false;
        };
        self.running = None;
        self.snapshot = Some(done.snapshot);
        if done.message.is_some() {
            self.message = done.message;
        }
        done.search_changed
    }

    /// Draw the panel at the right of the window, if it is open.
    pub fn show(&mut self, ui: &mut Ui, t: &Tokens) {
        if !self.open {
            return;
        }
        let frame = crate::theme::egui_style::side_panel_frame(t);
        egui::Panel::right("plugins")
            .frame(frame)
            .default_size(340.0)
            .min_size(260.0)
            .show(ui, |ui| self.contents(ui, t));
    }

    fn contents(&mut self, ui: &mut Ui, t: &Tokens) {
        let weak = |text: &str| {
            RichText::new(text)
                .color(t.color.text_weak)
                .size(t.font.small)
        };
        let mut job = None;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Plugins").size(t.font.heading).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Close").clicked() {
                    self.open = false;
                }
                if ui
                    .add_enabled(self.running.is_none(), Button::new("Refresh"))
                    .clicked()
                {
                    job = Some(Job::Refresh);
                }
            });
        });
        if let Some(snapshot) = &self.snapshot {
            ui.label(weak(&format!("Catalog: {}", snapshot.source)));
        }
        if let Some((label, _)) = &self.running {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(label.as_str());
            });
        } else if let Some(message) = &self.message {
            let (color, text) = match message {
                Ok(text) => (t.color.accent, text),
                Err(text) => (t.color.error, text),
            };
            ui.label(RichText::new(text).color(color));
        }
        ui.separator();

        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let idle = self.running.is_none();
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                match &snapshot.catalog {
                    Err(err) => {
                        ui.label(RichText::new(err).color(t.color.error));
                    }
                    Ok(catalog) => {
                        let installed: Vec<Pack> =
                            snapshot.installed.iter().flatten().cloned().collect();
                        let updates = catalog::available_updates(catalog, &installed).len();
                        if updates > 0
                            && ui
                                .add_enabled(idle, Button::new(format!("Update all ({updates})")))
                                .clicked()
                        {
                            job = Some(Job::UpdateAll);
                        }
                        for entry in &catalog.packs {
                            let pack = snapshot.installed(&entry.id);
                            let card = Card {
                                name: &entry.name,
                                kind: entry.kind,
                                version: &entry.version,
                                description: &entry.description,
                                installed: pack.map(|p| p.version.as_str()),
                                update: pack
                                    .filter(|p| catalog::newer(&entry.version, &p.version))
                                    .map(|_| entry),
                                active: snapshot.active.is_active(&entry.id),
                                id: &entry.id,
                            };
                            if let Some(j) = card.show(ui, t, idle, Some(entry)) {
                                job = Some(j);
                            }
                        }
                    }
                }
                // Packs installed from a file or address rather than the catalog.
                let catalog = snapshot.catalog.as_ref().ok();
                let others: Vec<&Pack> = snapshot
                    .installed
                    .iter()
                    .flatten()
                    .filter(|p| catalog.is_none_or(|c| c.find(&p.id).is_none()))
                    .collect();
                if !others.is_empty() {
                    ui.add_space(t.spacing.item_y * 2.0);
                    ui.label(RichText::new("Installed from a file").strong());
                    for pack in others {
                        let card = Card {
                            name: &pack.name,
                            kind: pack.kind,
                            version: &pack.version,
                            description: &pack.description,
                            installed: Some(&pack.version),
                            update: None,
                            active: snapshot.active.is_active(&pack.id),
                            id: &pack.id,
                        };
                        if let Some(j) = card.show(ui, t, idle, None) {
                            job = Some(j);
                        }
                    }
                }
                for broken in snapshot.installed.iter().filter_map(|p| p.as_ref().err()) {
                    ui.label(RichText::new(format!("Broken pack: {broken}")).color(t.color.error));
                }
                if let Some(catalog) = catalog.filter(|c| !c.planned.is_empty()) {
                    ui.add_space(t.spacing.item_y * 2.0);
                    ui.label(RichText::new("Coming later").strong());
                    for planned in &catalog.planned {
                        ui.label(RichText::new(&planned.name).color(t.color.text_weak));
                        ui.label(weak(&planned.description));
                    }
                }
            });
        if let Some(job) = job {
            self.start(job);
        }
    }
}

/// One pack in the list, with its buttons.
struct Card<'a> {
    id: &'a str,
    name: &'a str,
    kind: Kind,
    version: &'a str,
    description: &'a str,
    /// The installed version, if installed.
    installed: Option<&'a str>,
    /// The catalog entry to update to, if it is newer than the installed version.
    update: Option<&'a Entry>,
    active: bool,
}

impl Card<'_> {
    fn show(&self, ui: &mut Ui, t: &Tokens, idle: bool, entry: Option<&Entry>) -> Option<Job> {
        let mut job = None;
        crate::theme::egui_style::card_frame(t).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(self.name).strong());
                let version = self.installed.unwrap_or(self.version);
                ui.label(
                    RichText::new(format!("{} · {version}", plugins::kind_name(self.kind)))
                        .color(t.color.text_weak)
                        .size(t.font.small),
                );
            });
            if !self.description.is_empty() {
                ui.label(RichText::new(self.description).color(t.color.text_weak));
            }
            ui.horizontal_wrapped(|ui| match self.installed {
                None => {
                    if let Some(entry) = entry
                        && ui.add_enabled(idle, Button::new("Install")).clicked()
                    {
                        job = Some(Job::Install(entry.clone()));
                    }
                }
                Some(_) => {
                    if self.active && self.kind == Kind::Backdrop {
                        ui.add_enabled(false, Button::new("In use").selected(true));
                        if ui
                            .add_enabled(idle, Button::new("Turn off"))
                            .on_hover_text("Go back to the theme's background colours")
                            .clicked()
                        {
                            job = Some(Job::TurnOff(self.id.to_owned()));
                        }
                    } else if self.active {
                        ui.add_enabled(false, Button::new("In use").selected(true));
                    } else if ui.add_enabled(idle, Button::new("Use")).clicked() {
                        job = Some(Job::Use(self.id.to_owned()));
                    }
                    if let Some(entry) = self.update
                        && ui
                            .add_enabled(idle, Button::new(format!("Update to {}", entry.version)))
                            .clicked()
                    {
                        job = Some(Job::Install(entry.clone()));
                    }
                    if ui
                        .add_enabled(idle, Button::new("Remove"))
                        .on_hover_text("Delete the pack. The current look and search engine stay.")
                        .clicked()
                    {
                        job = Some(Job::Remove(self.id.to_owned()));
                    }
                }
            });
        });
        job
    }
}

/// Do one job and read the new state. Runs on the job's own thread.
fn run(job: Job, paths: &Paths) -> Done {
    let dir = &paths.plugins;
    let mut search_changed = false;
    let message = match job {
        Job::Refresh => None,
        Job::Install(entry) => {
            let source = catalog::catalog_source();
            let was_active = Active::load(dir).is_active(&entry.id);
            Some(
                catalog::install_entry(&entry, &source, dir)
                    .and_then(|pack| {
                        // A new version of a pack in use is turned on again at once.
                        if was_active {
                            plugins::use_pack(&pack.id, dir, &paths.theme, &paths.search)?;
                            search_changed = pack.kind == Kind::Search;
                        }
                        Ok(pack)
                    })
                    .map(|p| format!("Installed {} {}.", p.name, p.version)),
            )
        }
        Job::Use(id) => Some(
            plugins::use_pack(&id, dir, &paths.theme, &paths.search).map(|path| {
                search_changed = path == paths.search;
                // A background pack can switch on but still find no picture: say why here.
                let problem =
                    crate::backdrop::Settings::load(&plugins::backdrop_path(&paths.search))
                        .ok()
                        .filter(|s| s.source != crate::backdrop::Source::None)
                        .and_then(|s| crate::backdrop::find(&s).err());
                match problem {
                    Some(why) => format!("{id} is on, but no picture was found. {why}"),
                    None => format!("{id} is on."),
                }
            }),
        ),
        Job::Remove(id) => Some(plugins::remove(&id, dir).map(|()| format!("Removed {id}."))),
        Job::TurnOff(id) => {
            Some(plugins::turn_off(&id, dir, &paths.search).map(|()| format!("{id} is off.")))
        }
        Job::UpdateAll => {
            let source = catalog::catalog_source();
            Some(catalog::load(&source).and_then(|catalog| {
                let done =
                    catalog::update_all(&catalog, &source, dir, &paths.theme, &paths.search)?;
                search_changed = true;
                Ok(if done.is_empty() {
                    "Everything is up to date.".to_owned()
                } else {
                    format!("Updated {}.", done.join(", "))
                })
            }))
        }
    };
    if let Some(Err(err)) = &message {
        eprintln!("plugins: {err}");
    }
    Done {
        snapshot: Snapshot::read(dir),
        message,
        search_changed,
    }
}

/// The toolbar's Plugins button. Returns the action to take when it is clicked.
pub fn toolbar_button(ui: &mut Ui, t: &Tokens, open: bool) -> Option<Action> {
    let cmd = if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    };
    let icon = crate::theme::icons::Icon::Plugins;
    crate::chrome::icon_button(ui, t, icon, t.size.nav_button, open, true)
        .on_hover_text(format!(
            "Plugins: browse and install add-ons ({cmd}+Shift+P)"
        ))
        .clicked()
        .then_some(Action::TogglePlugins)
}
