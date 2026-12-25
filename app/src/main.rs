//! Cutting Room: a local desktop studio for YouTube videos (editor, review notes, thumbnails).
//! One native window: egui draws the screens on the CPU into a plain pixel buffer (softbuffer);
//! video frames from FFmpeg are copied straight into that buffer. No web view, no GPU process.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(feature = "drive")]
mod drive;
mod crash;
mod screens;
mod shell;

use cr_ui::{gfx, theme};

use egui_software_backend::{BufferMutRef, ColorFieldOrder, EguiSoftwareRender};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

struct Win {
    window: Rc<Window>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    egui_winit: egui_winit::State,
}

struct App {
    ctx: egui::Context,
    render: EguiSoftwareRender,
    win: Option<Win>,
    shell: Option<shell::Shell>,
    repaint_at: Option<Instant>,
    minimised: bool,
    dropped: Vec<std::path::PathBuf>,
    paste: bool,
    #[cfg(feature = "drive")]
    drive: Option<drive::Drive>,
}

impl App {
    fn redraw(&mut self) {
        let Some(w) = &mut self.win else { return };
        let size = w.window.inner_size();
        let (width, height) = (size.width.max(1), size.height.max(1));
        if size.width == 0 || size.height == 0 {
            return;
        }
        let shell = self.shell.as_mut().unwrap();
        if !self.dropped.is_empty() {
            shell.files_dropped(std::mem::take(&mut self.dropped));
        }
        if crash::background_failure() {
            shell.background_failure();
        }
        if std::mem::take(&mut self.paste) {
            shell.paste();
        }
        #[allow(unused_mut)]
        let mut raw = w.egui_winit.take_egui_input(&w.window);
        #[cfg(feature = "drive")]
        if let Some(d) = &mut self.drive {
            if d.step(&mut raw, self.ctx.pixels_per_point()) {
                shell.paste();
            }
        }
        let out = self.ctx.run_ui(raw, |ui| shell.ui(ui));
        w.egui_winit.handle_platform_output(&w.window, out.platform_output.clone());
        if shell.quit {
            return;
        }
        let blits = gfx::take();
        let fills = gfx::take_fills();
        let prims = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        if w.surface.resize(NonZeroU32::new(width).unwrap(), NonZeroU32::new(height).unwrap()).is_err() {
            return;
        }
        let Ok(mut buffer) = w.surface.buffer_mut() else { return };
        buffer.fill(theme::BG_U32);
        let px: &mut [[u8; 4]] = bytemuck::cast_slice_mut(&mut buffer);
        gfx::draw_fills(px, width as usize, height as usize, out.pixels_per_point, &fills);
        gfx::draw_all(px, width as usize, height as usize, out.pixels_per_point, &blits);
        drop(blits);
        let mut bref = BufferMutRef::new(px, width as usize, height as usize);
        self.render.render(&mut bref, &prims, &out.textures_delta, out.pixels_per_point);
        #[cfg(feature = "drive")]
        if let Some(f) = self.drive.as_mut().and_then(|d| d.shot.take()) {
            drive::save(bytemuck::cast_slice(&buffer), width, height, &f);
        }
        let _ = buffer.present();

        let delay = out.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.repaint_delay).unwrap_or(Duration::MAX);
        self.repaint_at = if delay == Duration::ZERO { Some(Instant::now()) } else if delay < Duration::from_secs(3600) { Some(Instant::now() + delay) } else { None };
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.win.is_some() {
            return;
        }
        let mut attrs = Window::default_attributes()
            .with_title("Cutting Room")
            .with_inner_size(winit::dpi::LogicalSize::new(1500.0, 940.0))
            .with_min_inner_size(winit::dpi::LogicalSize::new(980.0, 640.0))
            .with_visible(false);
        #[cfg(windows)]
        {
            use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
            if let Ok(i) = winit::window::Icon::from_resource(1, None) {
                attrs = attrs.with_window_icon(Some(i.clone())).with_taskbar_icon(Some(i));
            }
        }
        let window = Rc::new(el.create_window(attrs).expect("window"));
        // Fit the first window on smaller screens (and maximise it there), leaving the taskbar visible.
        if let Some(m) = window.current_monitor() {
            let sf = m.scale_factor();
            let (mw, mh) = (m.size().width as f64 / sf, m.size().height as f64 / sf);
            if mw < 1560.0 || mh < 1020.0 {
                let _ = window.request_inner_size(winit::dpi::LogicalSize::new((mw * 0.94).max(980.0), (mh * 0.88).max(640.0)));
                window.set_maximized(true);
            }
        }
        let sctx = softbuffer::Context::new(window.clone()).expect("softbuffer");
        let surface = softbuffer::Surface::new(&sctx, window.clone()).expect("surface");
        let egui_winit = egui_winit::State::new(self.ctx.clone(), egui::ViewportId::ROOT, &window, Some(window.scale_factor() as f32), None, None);
        // Paint the background before showing, so the window never flashes white.
        self.win = Some(Win { window: window.clone(), surface, egui_winit });
        self.shell = Some(shell::Shell::new(self.ctx.clone()));
        #[cfg(feature = "drive")]
        if self.drive.is_some() {
            window.set_maximized(false);
            let _ = window.request_inner_size(winit::dpi::PhysicalSize::new(1920, 991));
            window.set_visible(false);
            return;
        }
        self.redraw();
        window.set_visible(true);
        window.focus_window();
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(w) = &mut self.win else { return };
        let resp = w.egui_winit.on_window_event(&w.window, &event);
        if resp.repaint {
            w.window.request_redraw();
        }
        match event {
            WindowEvent::RedrawRequested => {
                self.redraw();
                if self.shell.as_ref().is_some_and(|s| s.quit) {
                    el.exit();
                }
            }
            WindowEvent::CloseRequested => {
                if let Some(s) = &mut self.shell {
                    if s.close_requested() {
                        el.exit();
                    } else {
                        w.window.request_redraw();
                    }
                }
            }
            // egui turns Ctrl+V into a text paste and says nothing when the clipboard holds a picture.
            WindowEvent::KeyboardInput { event: ref k, .. } if k.state.is_pressed() && !k.repeat => {
                use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};
                let m = w.egui_winit.egui_input().modifiers;
                let v = matches!(&k.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("v")) || k.physical_key == PhysicalKey::Code(KeyCode::KeyV);
                let ins = k.logical_key == Key::Named(NamedKey::Insert);
                if (m.ctrl && !m.alt && v) || (m.shift && ins) || k.logical_key == Key::Named(NamedKey::Paste) {
                    self.paste = true;
                    w.window.request_redraw();
                }
            }
            WindowEvent::DroppedFile(p) => {
                self.dropped.push(p);
                w.window.request_redraw();
            }
            WindowEvent::Resized(sz) => {
                let min = sz.width == 0 || sz.height == 0;
                if min != self.minimised {
                    self.minimised = min;
                    if let Some(s) = &mut self.shell {
                        s.minimised(min);
                    }
                    #[cfg(windows)]
                    if min {
                        trim_memory();
                    }
                }
                w.window.request_redraw();
            }
            _ => {}
        }
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, _e: ()) {
        if let Some(w) = &self.win {
            w.window.request_redraw();
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        // A hidden window gets no paint messages: draw on a timer instead.
        #[cfg(feature = "drive")]
        if self.drive.is_some() {
            if self.repaint_at.is_none_or(|t| t <= Instant::now()) {
                self.redraw();
                self.repaint_at = Some(Instant::now() + Duration::from_millis(16));
            }
            el.set_control_flow(ControlFlow::WaitUntil(self.repaint_at.unwrap()));
            return;
        }
        match self.repaint_at {
            Some(t) if t <= Instant::now() => {
                self.repaint_at = None;
                if let Some(w) = &self.win {
                    w.window.request_redraw();
                }
                el.set_control_flow(ControlFlow::Wait);
            }
            Some(t) => el.set_control_flow(ControlFlow::WaitUntil(t)),
            None => el.set_control_flow(ControlFlow::Wait),
        }
    }
}

/// Hands memory the app is not using back to Windows (after minimising).
#[cfg(windows)]
fn trim_memory() {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(2));
        unsafe {
            windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet(windows_sys::Win32::System::Threading::GetCurrentProcess());
        }
    });
}

fn main() {
    crash::install();
    crash::guard(run);
}

fn run() {
    let el = EventLoop::<()>::new().expect("event loop");
    let ctx = egui::Context::default();
    theme::install(&ctx);
    // egui asks for repaints from other threads (decoders, renders): wake the loop.
    let proxy = el.create_proxy();
    ctx.set_request_repaint_callback(move |info| {
        if info.delay.is_zero() {
            let _ = proxy.send_event(());
        }
    });
    let mut app = App {
        ctx,
        render: EguiSoftwareRender::new(ColorFieldOrder::Bgra),
        win: None,
        shell: None,
        repaint_at: None,
        minimised: false,
        dropped: vec![],
        paste: false,
        #[cfg(feature = "drive")]
        drive: drive::Drive::from_env(),
    };
    el.run_app(&mut app).expect("run");
}

