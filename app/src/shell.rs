//! The window's frame: top bar with tabs, the welcome screen, dialogs, toasts, shortcuts, drag and drop,
//! and the hand-offs between screens (the old app.js).

use crate::screens::{colab_dlg::ColabDialog, edit::Editor, export::Export, render_dlg::RenderDialog, review::ReviewScreen, settings_dlg::SettingsDialog, thumbs::Thumbs, welcome::Welcome};
use cr_ui::state::{Event, Saved, Studio, Tab};
use cr_ui::theme::{self, INK, LN, MARK, MU};
use egui::{Color32, Key, Modifiers, RichText, Stroke, Ui};

pub struct Shell {
    pub st: Studio,
    pub quit: bool,
    welcome: Option<Welcome>,
    editor: Editor,
    review: ReviewScreen,
    thumbs: Thumbs,
    export: Export,
    render: RenderDialog,
    colab: ColabDialog,
    settings: SettingsDialog,
    shown: Option<Tab>,
    gen: u64,
    minimised: bool,
    /// Closing was refused once because saving failed.
    close_anyway: bool,
}

impl Shell {
    pub fn new(ctx: egui::Context) -> Shell {
        let mut st = Studio::new(ctx);
        let mut welcome = Some(Welcome::new(&st));
        // A project folder (or its project.json) given on the command line, else the last project.
        let arg = std::env::args().nth(1).map(std::path::PathBuf::from).filter(|p| p.exists());
        if let Some(a) = arg {
            let dir = if a.is_file() { a.parent().map(|p| p.to_path_buf()).unwrap_or(a) } else { a };
            if st.open_project(&dir).is_ok() {
                welcome = None;
            }
        } else if st.settings.reopen_last() {
            if let Some(r) = st.settings.recent().first() {
                if std::path::Path::new(&r.dir).join("project.json").exists() && st.open_project(std::path::Path::new(&r.dir)).is_ok() {
                    welcome = None;
                }
            }
        }
        Shell {
            st,
            quit: false,
            welcome,
            editor: Editor::new(),
            review: ReviewScreen::new(),
            thumbs: Thumbs::new(),
            export: Export::new(),
            render: RenderDialog::default(),
            colab: ColabDialog::default(),
            settings: SettingsDialog::default(),
            shown: None,
            gen: 0,
            minimised: false,
            close_anyway: false,
        }
    }

    pub fn files_dropped(&mut self, paths: Vec<std::path::PathBuf>) {
        if self.st.has_project() && self.welcome.is_none() {
            let paths = if self.st.tab == Tab::Thumbs { self.thumbs.drop_files(paths, &mut self.st) } else { paths };
            if !paths.is_empty() {
                self.st.emit(Event::Import(paths));
            }
        }
    }
    /// Ctrl+V with a picture, or picture files, on the clipboard: a photo layer on the Thumbnails tab.
    pub fn paste(&mut self) {
        let busy = self.st.ctx.memory(|m| m.focused().is_some() || m.top_modal_layer().is_some());
        if self.st.tab != Tab::Thumbs || !self.st.has_project() || self.welcome.is_some() || busy || !self.thumbs.can_paste() {
            return;
        }
        let Ok(mut cb) = arboard::Clipboard::new() else { return };
        // Files copied in Explorer come first: they keep their full quality.
        if let Ok(files) = cb.get().file_list() {
            if !files.is_empty() {
                let n = files.len();
                if self.thumbs.drop_files(files, &mut self.st).len() == n {
                    self.st.toast("Only pictures can be pasted here.");
                }
                return;
            }
        }
        match cb.get_image() {
            Ok(img) => self.thumbs.paste_image(img.width as u32, img.height as u32, img.bytes.into_owned(), &mut self.st),
            Err(_) => self.st.toast("There is no picture on the clipboard."),
        }
    }
    pub fn minimised(&mut self, m: bool) {
        self.minimised = m;
        if m {
            self.hide_current();
        } else {
            self.shown = None; // shown again on the next frame
        }
    }
    pub fn background_failure(&mut self) {
        self.st.toast("A background job failed. If something looks stuck, save and restart Cutting Room.");
    }
    /// The window's close button: save first. Returns true when it may close.
    pub fn close_requested(&mut self) -> bool {
        if self.render.busy() {
            self.st.toast("A render is running. Cancel it first, or wait for it to finish.");
            return false;
        }
        self.hide_current();
        self.st.save_now();
        if self.st.saved == cr_ui::state::Saved::Failed && !self.close_anyway {
            self.close_anyway = true;
            self.shown = None;
            self.st.toast("Your last changes could not be saved. Close again to quit without them.");
            return false;
        }
        true
    }
    fn hide_current(&mut self) {
        if let Some(t) = self.shown.take() {
            match t {
                Tab::Edit => self.editor.on_hide(&mut self.st),
                Tab::Review => self.review.on_hide(&mut self.st),
                Tab::Thumbs => self.thumbs.on_hide(&mut self.st),
                Tab::Export => self.export.on_hide(&mut self.st),
            }
        }
    }

    fn set_tab(&mut self, t: Tab) {
        if self.st.tab != t {
            self.hide_current();
            self.st.tab = t;
        }
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        self.st.tick();
        if std::mem::take(&mut self.st.external) {
            self.editor.external(&mut self.st);
        }
        self.keys(ui);
        if self.minimised {
            return;
        }
        // A different project: every screen starts over.
        if self.st.project_gen != self.gen {
            self.gen = self.st.project_gen;
            self.hide_current();
            self.editor.reset(&mut self.st);
            self.review.reset(&mut self.st);
            self.thumbs.reset(&mut self.st);
            self.export.reset(&mut self.st);
        }
        let ctx = ui.ctx().clone();
        if let Some(w) = &mut self.welcome {
            if let Some(done) = w.ui(ui, &mut self.st) {
                if done {
                    self.welcome = None;
                } else if self.st.has_project() {
                    self.welcome = None; // Escape: back to the project
                }
            }
        } else if self.st.has_project() {
            self.top_bar(ui);
            if self.shown != Some(self.st.tab) {
                self.hide_current();
                match self.st.tab {
                    Tab::Edit => self.editor.on_show(&mut self.st),
                    Tab::Review => self.review.on_show(&mut self.st),
                    Tab::Thumbs => self.thumbs.on_show(&mut self.st),
                    Tab::Export => self.export.on_show(&mut self.st),
                }
                self.shown = Some(self.st.tab);
            }
            egui::CentralPanel::default().frame(egui::Frame::new()).show_inside(ui, |ui| match self.st.tab {
                Tab::Edit => self.editor.ui(ui, &mut self.st),
                Tab::Review => self.review.ui(ui, &mut self.st),
                Tab::Thumbs => self.thumbs.ui(ui, &mut self.st),
                Tab::Export => self.export.ui(ui, &mut self.st),
            });
        } else {
            self.welcome = Some(Welcome::new(&self.st));
        }

        // Dialogs over everything.
        if self.st.has_project() {
            self.render.ui(&ctx, &mut self.st, &mut self.editor);
            self.colab.ui(&ctx, &mut self.st, &mut self.editor);
        }
        self.settings.ui(&ctx, &mut self.st);
        self.toast(&ctx);
        self.events();
    }

    fn events(&mut self) {
        for _ in 0..8 {
            let evs = std::mem::take(&mut self.st.events);
            if evs.is_empty() {
                break;
            }
            for e in evs {
                match &e {
                    Event::Tab(t) => self.set_tab(*t),
                    Event::ReviewOpen { .. } | Event::ReviewUndoDelete => {
                        self.set_tab(Tab::Review);
                        self.review.event(&e, &mut self.st);
                    }
                    Event::ThumbAddImage { .. } => {
                        self.set_tab(Tab::Thumbs);
                        self.thumbs.event(&e, &mut self.st);
                    }
                    Event::Import(_) => {
                        self.set_tab(Tab::Edit);
                        self.editor.event(&e, &mut self.st);
                    }
                    Event::ShowFile(f) => cr_ui::state::show_in_folder(f),
                    Event::OpenRender => self.render.open(&mut self.st, &self.editor, &mut self.settings),
                    Event::OpenColab => self.colab.open(&mut self.st, &mut self.editor, None),
                    _ => {
                        self.editor.event(&e, &mut self.st);
                        self.review.event(&e, &mut self.st);
                        self.thumbs.event(&e, &mut self.st);
                        self.export.event(&e, &mut self.st);
                    }
                }
                if let Some(o) = self.render.take_colab() {
                    self.colab.open(&mut self.st, &mut self.editor, Some(o));
                }
            }
        }
        if let Some(o) = self.render.take_colab() {
            self.colab.open(&mut self.st, &mut self.editor, Some(o));
        }
    }

    fn keys(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S)) {
            self.st.save_now();
            if self.st.has_project() {
                self.st.toast("Saved.");
            }
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::N)) {
            self.hide_current();
            self.welcome = Some(Welcome::new(&self.st));
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O)) {
            self.pick_project();
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::I)) && self.st.has_project() {
            let p = cr_ui::state::dialog::open_media("Import video, audio or pictures");
            if !p.is_empty() {
                self.st.emit(Event::Import(p));
            }
        }
    }

    fn pick_project(&mut self) {
        let start = self.st.settings.projects_dir();
        if let Some(d) = cr_ui::state::dialog::pick_folder("Open a Cutting Room project folder", Some(&start)) {
            match self.st.open_project(&d) {
                Ok(()) => self.welcome = None,
                Err(e) => self.st.toast(e),
            }
        }
    }

    fn top_bar(&mut self, ui: &mut Ui) {
        egui::Panel::top("top").exact_size(50.0).frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::symmetric(12, 8)).stroke(Stroke::new(1.0_f32, LN))).show_inside(ui, |ui| {
            ui.horizontal_centered(|ui| {
                cr_ui::widgets::logo(ui);
                ui.label(RichText::new("Cutting Room").font(theme::bold(15.0)));
                let name = self.st.p().name.clone();
                ui.add(egui::Label::new(RichText::new(name).color(MU).font(theme::semi(14.0))).truncate()).on_hover_text(self.st.dir().to_string_lossy());
                // Tabs in the middle.
                let n_rev: usize = self.st.p().reviews.iter().map(crate::screens::review::note_count).sum();
                let n_th = self.st.p().thumbs.len();
                let tabs = [(Tab::Edit, "Edit".to_string()), (Tab::Review, if n_rev > 0 { format!("Review {n_rev}") } else { "Review".into() }), (Tab::Thumbs, if n_th > 0 { format!("Thumbnails {n_th}") } else { "Thumbnails".into() }), (Tab::Export, "Export".into())];
                let tabs_w = 380.0;
                let left = (ui.available_width() - tabs_w) / 2.0 - 220.0;
                if left > 0.0 {
                    ui.add_space(left);
                }
                egui::Frame::new().fill(theme::FIELD).stroke(Stroke::new(1.0_f32, LN)).corner_radius(11).inner_margin(egui::Margin::same(3)).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (t, label) in tabs {
                        let on = self.st.tab == t;
                        let b = egui::Button::new(RichText::new(label).color(if on { Color32::from_rgb(0x11, 0x11, 0x11) } else { MU }).font(if on { theme::semi(13.0) } else { egui::FontId::proportional(13.0) }))
                            .fill(if on { INK } else { Color32::TRANSPARENT })
                            .stroke(Stroke::NONE)
                            .corner_radius(8)
                            .min_size(egui::vec2(0.0, 28.0));
                        if ui.add(b).clicked() {
                            self.set_tab(t);
                        }
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if cr_ui::widgets::primary(ui, "Render video").clicked() {
                        self.st.emit(Event::OpenRender);
                    }
                    if ui.add(egui::Button::new("⚙").frame(false)).on_hover_text("Settings").clicked() {
                        self.settings.open(&mut self.st);
                    }
                    ui.menu_button("Projects", |ui| {
                        if ui.button("New project…   Ctrl+N").clicked() {
                            self.hide_current();
                            self.welcome = Some(Welcome::new(&self.st));
                            ui.close();
                        }
                        if ui.button("Open project…   Ctrl+O").clicked() {
                            ui.close();
                            self.pick_project();
                        }
                        if ui.button("Import media…   Ctrl+I").clicked() {
                            ui.close();
                            let p = cr_ui::state::dialog::open_media("Import video, audio or pictures");
                            if !p.is_empty() {
                                self.st.emit(Event::Import(p));
                            }
                        }
                        if ui.button("Show project folder").clicked() {
                            ui.close();
                            cr_ui::state::open_path(&self.st.dir().to_string_lossy());
                        }
                    });
                    let (txt, col) = match self.st.saved {
                        Saved::Saved => ("Saved", theme::DIM),
                        Saved::Saving => ("Saving…", theme::DIM),
                        Saved::Failed => ("Not saved!", theme::DANGER),
                    };
                    ui.label(RichText::new(txt).size(12.0).color(col));
                });
            });
        });
    }

    fn toast(&mut self, ctx: &egui::Context) {
        let Some(t) = &self.st.toast else { return };
        let (msg, action) = (t.msg.clone(), t.action.clone());
        let mut clicked = None;
        egui::Area::new("toast".into()).anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -24.0)).order(egui::Order::Tooltip).show(ctx, |ui| {
            egui::Frame::new().fill(MARK).corner_radius(10).inner_margin(egui::Margin::symmetric(14, 9)).shadow(egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(140) }).show(ui, |ui| {
                ui.horizontal(|ui| {
                    // Laid out at a fixed width: the area only offers the size of the last message.
                    let text = ui.painter().layout(msg.clone(), theme::semi(13.0), Color32::from_rgb(0x17, 0x15, 0x0a), 460.0);
                    ui.add(egui::Label::new(text).wrap_mode(egui::TextWrapMode::Extend));
                    if let Some((label, ev)) = &action {
                        let b = egui::Button::new(RichText::new(label).color(MARK)).fill(Color32::from_rgb(0x11, 0x11, 0x11));
                        if ui.add(b).clicked() {
                            clicked = Some(ev.clone());
                        }
                    }
                });
            });
        });
        if let Some(ev) = clicked {
            self.st.toast = None;
            self.st.emit(ev);
        }
    }
}

