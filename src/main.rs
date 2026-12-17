#![windows_subsystem = "windows"]

use eframe::egui;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::{
    SHGetFileInfoW, SHGetImageList, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON,
    SHGFI_SYSICONINDEX, SHIL_EXTRALARGE, SHIL_JUMBO,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetClassNameW, GetCursorPos, GetForegroundWindow, GetIconInfo,
    GetSystemMetrics, GetWindowPlacement, IsIconic, IsWindowVisible, HICON, ICONINFO,
    SM_CYSCREEN, SW_SHOWMAXIMIZED, WINDOWPLACEMENT,
};

const BASE_ICON_SIZE: f32 = 46.0;
const MAX_ICON_SIZE: f32 = 72.0;
const EFFECT_RADIUS: f32 = 135.0;
const PILL_WIDTH: f32 = 64.0;
const WINDOW_WIDTH: f32 = 110.0;

#[derive(Serialize, Deserialize, Clone)]
struct AppEntry {
    name: String,
    path: String,
}

#[derive(Serialize, Deserialize)]
struct DockConfig {
    auto_hide_mode: String,
    apps: Vec<AppEntry>,
}

impl Default for DockConfig {
    fn default() -> Self {
        Self {
            auto_hide_mode: "smart".to_string(),
            apps: vec![
                AppEntry { name: "File Explorer".into(), path: "C:\\Windows\\explorer.exe".into() },
                AppEntry { name: "Notepad".into(), path: "C:\\Windows\\System32\\notepad.exe".into() },
                AppEntry { name: "Command Prompt".into(), path: "C:\\Windows\\System32\\cmd.exe".into() },
                AppEntry { name: "Calculator".into(), path: "C:\\Windows\\System32\\calc.exe".into() },
            ],
        }
    }
}

struct WinDockApp {
    config: DockConfig,
    config_path: PathBuf,
    textures: HashMap<String, egui::TextureHandle>,
    current_sizes: Vec<f32>,
    hide_offset: f32,
    menu_open: bool,
    pending_remove: Option<usize>,
    pending_add: bool,
}
impl WinDockApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        unsafe { let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED); }

        let config_path = dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".custom_win_dock.json");

        let config: DockConfig = std::fs::read_to_string(&config_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        let current_sizes = vec![BASE_ICON_SIZE; config.apps.len()];
        let mut app = Self {
            config,
            config_path,
            textures: HashMap::new(),
            current_sizes,
            hide_offset: 0.0,
            menu_open: false,
            pending_remove: None,
            pending_add: false,
        };
        app.save_config();
        app.preload_icons(&cc.egui_ctx);
        app
    }

    fn save_config(&self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.config) {
            let _ = std::fs::write(&self.config_path, json);
        }
    }

    fn preload_icons(&mut self, ctx: &egui::Context) {
        for entry in &self.config.apps {
            if !self.textures.contains_key(&entry.path) {
                let img = extract_windows_icon(&entry.path).unwrap_or_else(fallback_icon);
                let tex = ctx.load_texture(&entry.path, img, egui::TextureOptions::LINEAR);
                self.textures.insert(entry.path.clone(), tex);
            }
        }
    }

    fn launch_app(path: &str) {
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let _ = Command::new("cmd")
            .args(["/C", "start", "", path])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }

    fn render_context_menu(&mut self, ui: &mut egui::Ui, target: Option<(usize, String)>) {
        if ui.button("Add Application...").clicked() {
            self.pending_add = true;
            ui.close_menu();
        }
        if let Some((idx, name)) = target {
            if ui.button(format!("Remove {}", name)).clicked() {
                self.pending_remove = Some(idx);
                ui.close_menu();
            }
        }
        ui.separator();
        let is_smart = self.config.auto_hide_mode == "smart";
        if ui.radio(is_smart, "Auto-Hide: Maximized Windows Only").clicked() {
            self.config.auto_hide_mode = "smart".into();
            self.save_config();
            ui.close_menu();
        }
        if ui.radio(!is_smart, "Auto-Hide: Always").clicked() {
            self.config.auto_hide_mode = "always".into();
            self.save_config();
            ui.close_menu();
        }
        ui.separator();
        if ui.button("Quit Dock").clicked() {
            std::process::exit(0);
        }
    }
}
impl eframe::App for WinDockApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint();

        if self.pending_add {
            self.pending_add = false;
            if let Some(file) = rfd::FileDialog::new()
                .set_directory("C:\\Program Files")
                .add_filter("Programs", &["exe", "lnk"])
                .pick_file()
            {
                let name = file
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("App")
                    .to_string();
                let path = file.to_string_lossy().to_string();
                self.config.apps.push(AppEntry { name, path });
                self.current_sizes.push(BASE_ICON_SIZE);
                self.save_config();
                self.preload_icons(ctx);
            }
        }

        if let Some(idx) = self.pending_remove.take() {
            if idx < self.config.apps.len() {
                self.config.apps.remove(idx);
                self.current_sizes.remove(idx);
                self.save_config();
            }
        }

        let (cursor_x, cursor_y) = get_cursor_pos();
        let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) } as f32;

        let item_count = self.config.apps.len().max(1) as f32;
        let dock_height = (item_count * (BASE_ICON_SIZE + 12.0) + 44.0).min(screen_h - 40.0);

        let at_left_edge = cursor_x <= 6.0;
        let visible_x = 8.0;
        let hidden_x = -PILL_WIDTH - 10.0;
        let current_x = visible_x + (hidden_x - visible_x) * self.hide_offset;
        let dock_y = (screen_h - dock_height) * 0.5;

        let in_hover_zone = self.hide_offset < 0.5
            && cursor_x >= 0.0
            && cursor_x <= (current_x + WINDOW_WIDTH)
            && cursor_y >= (dock_y - 25.0)
            && cursor_y <= (dock_y + dock_height + 25.0);

        let should_hide = if self.menu_open || at_left_edge || in_hover_zone {
            false
        } else if self.config.auto_hide_mode == "always" {
            true
        } else {
            is_foreground_window_maximized()
        };

        let target_hide = if should_hide { 1.0 } else { 0.0 };
        self.hide_offset += (target_hide - self.hide_offset) * 0.22;
        if (target_hide - self.hide_offset).abs() < 0.005 {
            self.hide_offset = target_hide;
        }

        let final_x = visible_x + (hidden_x - visible_x) * self.hide_offset;
        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(final_x, dock_y)));
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(WINDOW_WIDTH, dock_height)));

        let panel_frame = egui::Frame::none().fill(egui::Color32::TRANSPARENT);
        egui::CentralPanel::default().frame(panel_frame).show(ctx, |ui| {
            let pill_rect = egui::Rect::from_min_size(
                egui::pos2(0.0, 4.0),
                egui::vec2(PILL_WIDTH, dock_height - 8.0),
            );

            ui.painter().rect(
                pill_rect,
                egui::Rounding::same(18.0),
                egui::Color32::from_rgba_unmultiplied(26, 26, 30, 205),
                egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 45)),
            );

            let bg_resp = ui.interact(pill_rect, ui.id().with("dock_bg"), egui::Sense::click());
            bg_resp.context_menu(|ui| {
                self.menu_open = true;
                self.render_context_menu(ui, None);
            });

            let hovering_dock = self.hide_offset < 0.25 && in_hover_zone;
            let local_cursor_y = cursor_y - dock_y;

            let total_spacing = (self.config.apps.len().saturating_sub(1) as f32) * 10.0;
            let mut y_cursor =
                (dock_height - (self.current_sizes.iter().sum::<f32>() + total_spacing)) * 0.5;

            for i in 0..self.config.apps.len() {
                let item_center_y = y_cursor + self.current_sizes[i] * 0.5;
                let target_size = if hovering_dock {
                    let dist = (local_cursor_y - item_center_y).abs();
                    if dist < EFFECT_RADIUS {
                        let factor = 1.0 - (dist / EFFECT_RADIUS);
                        BASE_ICON_SIZE + (MAX_ICON_SIZE - BASE_ICON_SIZE) * factor.powf(1.6)
                    } else {
                        BASE_ICON_SIZE
                    }
                } else {
                    BASE_ICON_SIZE
                };

                self.current_sizes[i] += (target_size - self.current_sizes[i]) * 0.25;
                let size = self.current_sizes[i];

                let x_pos = (PILL_WIDTH - BASE_ICON_SIZE) * 0.5;
                let icon_rect =
                    egui::Rect::from_min_size(egui::pos2(x_pos, y_cursor), egui::vec2(size, size));

                let app_entry = &self.config.apps[i];
                if let Some(tex) = self.textures.get(&app_entry.path) {
                    ui.painter().image(
                        tex.id(),
                        icon_rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                }

                let resp = ui.interact(icon_rect, ui.id().with(i), egui::Sense::click());
                if resp.clicked() {
                    Self::launch_app(&app_entry.path);
                }

                let app_name = app_entry.name.clone();
                resp.on_hover_text(&app_name).context_menu(|ui| {
                    self.menu_open = true;
                    self.render_context_menu(ui, Some((i, app_name.clone())));
                });

                y_cursor += size + 10.0;
            }

            if !ctx.memory(|m| m.any_popup_open()) {
                self.menu_open = false;
            }
        });
    }
}
fn get_cursor_pos() -> (f32, f32) {
    unsafe {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_ok() {
            (pt.x as f32, pt.y as f32)
        } else {
            (500.0, 500.0)
        }
    }
}

fn is_foreground_window_maximized() -> bool {
    unsafe {
        let hwnd: HWND = GetForegroundWindow();
        if hwnd.0.is_null() {
            return false;
        }

        let mut class_buf = [0u16; 64];
        let len = GetClassNameW(hwnd, &mut class_buf);
        if len > 0 {
            let class_name = String::from_utf16_lossy(&class_buf[..len as usize]);
            if matches!(class_name.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd") {
                return false;
            }
        }

        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return false;
        }

        let mut placement = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if GetWindowPlacement(hwnd, &mut placement).is_ok() {
            return placement.showCmd == SW_SHOWMAXIMIZED.0 as u32;
        }
        false
    }
}

fn extract_windows_icon(path_str: &str) -> Option<egui::ColorImage> {
    let wide: Vec<u16> = OsStr::new(path_str).encode_wide().chain(Some(0)).collect();
    unsafe {
        let mut shfi = SHFILEINFOW::default();
        let res = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut shfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX,
        );

        if res != 0 {
            for list_type in [SHIL_JUMBO, SHIL_EXTRALARGE] {
                if let Ok(image_list) = SHGetImageList::<IImageList>(list_type as i32) {
                    if let Ok(hicon) = image_list.GetIcon(shfi.iIcon, ILD_TRANSPARENT.0) {
                        if !hicon.0.is_null() {
                            let img = hicon_to_color_image(hicon);
                            let _ = DestroyIcon(hicon);
                            if img.is_some() {
                                return img;
                            }
                        }
                    }
                }
            }
        }

        let mut shfi_fallback = SHFILEINFOW::default();
        let res_fb = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut shfi_fallback),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if res_fb == 0 || shfi_fallback.hIcon.0.is_null() {
            return None;
        }
        let img = hicon_to_color_image(shfi_fallback.hIcon);
        let _ = DestroyIcon(shfi_fallback.hIcon);
        img
    }
}

unsafe fn hicon_to_color_image(hicon: HICON) -> Option<egui::ColorImage> {
    let mut icon_info = ICONINFO::default();
    if GetIconInfo(hicon, &mut icon_info).is_err() {
        return None;
    }

    let mut bmp = BITMAP::default();
    let got_obj = GetObjectW(
        icon_info.hbmColor,
        std::mem::size_of::<BITMAP>() as i32,
        Some(&mut bmp as *mut _ as *mut _),
    );

    let width = if got_obj > 0 && bmp.bmWidth > 0 { bmp.bmWidth as usize } else { 48 };
    let height = if got_obj > 0 && bmp.bmHeight > 0 { bmp.bmHeight as usize } else { 48 };

    let hdc = GetDC(HWND::default());
    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut pixels = vec![0u8; width * height * 4];
    let rows = GetDIBits(
        hdc,
        icon_info.hbmColor,
        0,
        height as u32,
        Some(pixels.as_mut_ptr() as *mut _),
        &mut bmi,
        DIB_RGB_COLORS,
    );

    ReleaseDC(HWND::default(), hdc);
    if !icon_info.hbmColor.0.is_null() { let _ = DeleteObject(icon_info.hbmColor); }
    if !icon_info.hbmMask.0.is_null() { let _ = DeleteObject(icon_info.hbmMask); }

    if rows == 0 {
        return None;
    }

    for chunk in pixels.chunks_exact_mut(4) {
        chunk.swap(0, 2);
    }

    Some(egui::ColorImage::from_rgba_unmultiplied([width, height], &pixels))
}

fn fallback_icon() -> egui::ColorImage {
    let size = 32;
    let pixels = vec![70u8, 135, 255, 255].repeat(size * size);
    egui::ColorImage::from_rgba_unmultiplied([size, size], &pixels)
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_inner_size([WINDOW_WIDTH, 320.0])
            .with_position([8.0, 200.0]),
        ..Default::default()
    };

    eframe::run_native(
        "WinDock",
        options,
        Box::new(|cc| Ok(Box::new(WinDockApp::new(cc)))),
    )
}
