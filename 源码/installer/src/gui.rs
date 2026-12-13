// 安装程序的图形界面。
//
// 一屏一屏走：安装位置 → 选项 → 进度 → 完成。窗口无系统边框，标题栏自己画
// （拖动靠 `ViewportCommand::StartDrag`），配色与 Antumbra / Facula 一致：
// 近黑底、暗金强调色、日食环徽记。中文字体直接借系统的黑体/雅黑，装不进字体就
// 保持 egui 默认字形——不至于因为字体缺失而崩。
//
// 真正的安装动作在后台线程里跑（`crate::install`），界面只读共享快照，
// 所以进度条、文件名、日志都能实时刷新，窗口也不会卡住。

use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin,
    Rect, RichText, Stroke, StrokeKind, Vec2,
};

use crate::{Choices, Sink, Stage, DIR_NAME, PRODUCT, VERSION};

// ---------------------------------------------------------------- 配色

const BG: Color32 = Color32::from_rgb(0x0c, 0x0c, 0x11);
const RAIL: Color32 = Color32::from_rgb(0x11, 0x11, 0x18);
const CARD: Color32 = Color32::from_rgb(0x17, 0x17, 0x1f);
const CARD_SOFT: Color32 = Color32::from_rgb(0x1e, 0x1e, 0x27);
const LINE: Color32 = Color32::from_rgb(0x2a, 0x2a, 0x35);
const TEXT: Color32 = Color32::from_rgb(0xec, 0xeb, 0xf1);
const MUTED: Color32 = Color32::from_rgb(0x8c, 0x8c, 0x9a);
const DIM: Color32 = Color32::from_rgb(0x5e, 0x5e, 0x6a);
const ACCENT: Color32 = Color32::from_rgb(0xe8, 0xb4, 0x5a);
const ACCENT_HOVER: Color32 = Color32::from_rgb(0xf2, 0xc4, 0x76);
const ACCENT_PRESS: Color32 = Color32::from_rgb(0xd2, 0x9c, 0x42);
const ACCENT_DIM: Color32 = Color32::from_rgb(0x6b, 0x53, 0x28);
const OK: Color32 = Color32::from_rgb(0x74, 0xd0, 0x9c);
const ERR: Color32 = Color32::from_rgb(0xe0, 0x6a, 0x74);

const WIN_W: f32 = 980.0;
const WIN_H: f32 = 660.0;
const TITLEBAR_H: f32 = 46.0;
const RAIL_W: f32 = 272.0;
const FOOTER_H: f32 = 72.0;

/// 窗口图标：128×128 裸 RGBA（与 IDE 同一个日食环徽记）。
const EMBLEM_RGBA: &[u8] = include_bytes!("../../assets/dfrisc-ide-128.rgba");

fn app_icon() -> egui::IconData {
    egui::IconData {
        rgba: EMBLEM_RGBA.to_vec(),
        width: 128,
        height: 128,
    }
}

// ---------------------------------------------------------------- 进度快照

/// 后台线程写的共享状态。界面每帧读一份拷贝，锁只握一瞬。
#[derive(Clone, Default)]
struct Snap {
    /// 0 扫描 / 1 释放 / 2 配置 / 3 完成 / 4 失败
    stage: u8,
    total_files: usize,
    done_files: usize,
    total_bytes: u64,
    done_bytes: u64,
    current: String,
    log: Vec<String>,
    error: Option<String>,
    finished: bool,
}

struct GuiSink {
    snap: Arc<Mutex<Snap>>,
    ctx: egui::Context,
}

impl GuiSink {
    fn edit(&self, f: impl FnOnce(&mut Snap)) {
        if let Ok(mut s) = self.snap.lock() {
            f(&mut s);
        }
        self.ctx.request_repaint();
    }
}

impl Sink for GuiSink {
    fn stage(&self, stage: Stage) {
        let code = match stage {
            Stage::Scan => 0,
            Stage::Extract => 1,
            Stage::Configure => 2,
            Stage::Done => 3,
        };
        self.edit(|s| s.stage = code);
    }
    fn totals(&self, files: usize, bytes: u64) {
        self.edit(|s| {
            s.total_files = files;
            s.total_bytes = bytes;
        });
    }
    fn file(&self, name: &str, files_done: usize, bytes_done: u64) {
        self.edit(|s| {
            s.current = name.to_string();
            s.done_files = files_done;
            s.done_bytes = bytes_done;
        });
    }
    fn log(&self, msg: String) {
        self.edit(|s| {
            s.log.push(msg);
            if s.log.len() > 12 {
                s.log.remove(0);
            }
        });
    }
}

// ---------------------------------------------------------------- 界面状态

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Locate = 0,
    Options = 1,
    Progress = 2,
    Finish = 3,
}

const STEPS: [(&str, &str); 4] = [
    ("位置", "选择安装目录"),
    ("选项", "快捷方式与 PATH"),
    ("安装", "释放组件"),
    ("完成", "开始使用"),
];

pub struct App {
    page: Page,
    dir_text: String,
    elevated: bool,
    shortcuts: bool,
    path_entry: bool,
    launch_after: bool,
    legacy: Option<PathBuf>,
    clean_legacy: bool,
    already_installed: bool,
    snap: Option<Arc<Mutex<Snap>>>,
    emblem: Option<egui::TextureHandle>,
    t: f32,
    launched: bool,
    close_requested: bool,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_cjk(&cc.egui_ctx);
        style(&cc.egui_ctx);
        cc.egui_ctx.set_theme(egui::Theme::Dark);

        let elevated = crate::is_elevated();
        let dir = crate::default_dir(elevated);
        let legacy = crate::legacy_dir();
        let legacy = if legacy != dir && legacy.join("uninstall.ps1").is_file() {
            Some(legacy)
        } else {
            None
        };
        let already_installed = dir.join("bin").join("antumbra.exe").is_file();

        // 开发用：NOCTURNE_SETUP_PAGE=1/2/3 可直接落在某一页看版面（正常安装不会用到）
        let page = match std::env::var("NOCTURNE_SETUP_PAGE").ok().and_then(|v| v.parse::<u8>().ok()) {
            Some(1) => Page::Options,
            Some(2) => Page::Progress,
            Some(3) => Page::Finish,
            _ => Page::Locate,
        };

        App {
            page,
            dir_text: dir.display().to_string(),
            elevated,
            shortcuts: true,
            path_entry: true,
            launch_after: true,
            legacy,
            clean_legacy: true,
            already_installed,
            snap: None,
            emblem: None,
            t: 0.0,
            launched: false,
            close_requested: false,
        }
    }

    fn dir(&self) -> PathBuf {
        PathBuf::from(self.dir_text.trim())
    }

    fn dir_problem(&self) -> Option<&'static str> {
        let s = self.dir_text.trim();
        if s.is_empty() {
            return Some("安装目录不能为空");
        }
        if s.len() < 3 {
            return Some("路径太短，看起来不是一个目录");
        }
        if s.contains('"') || s.contains('|') || s.contains('*') || s.contains('?') {
            return Some("路径里不能包含 \" | * ? 这些字符");
        }
        if !PathBuf::from(s).is_absolute() {
            return Some("请填写完整路径（例如 C:\\Program Files\\NocturneStudio）");
        }
        None
    }

    fn start_install(&mut self, ctx: &egui::Context) {
        if self.dir_problem().is_some() {
            return;
        }
        if self.snap.is_some() {
            return;
        }
        let mut choices = Choices::new(self.elevated);
        choices.dir = self.dir();
        choices.shortcuts = self.shortcuts;
        choices.path_entry = self.path_entry;
        choices.launch = self.launch_after;
        choices.clean_legacy = if self.clean_legacy {
            self.legacy.clone()
        } else {
            None
        };

        let snap = Arc::new(Mutex::new(Snap::default()));
        self.snap = Some(snap.clone());
        self.page = Page::Progress;

        let sink = GuiSink {
            snap: snap.clone(),
            ctx: ctx.clone(),
        };
        let ctx2 = ctx.clone();
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("setup.exe"));
        std::thread::spawn(move || {
            // 让界面先把进度页画出来，再去干重活
            std::thread::sleep(Duration::from_millis(140));
            match crate::install(&exe, &choices, &sink) {
                Ok(()) => {
                    if let Ok(mut s) = snap.lock() {
                        s.finished = true;
                        s.stage = 3;
                    }
                }
                Err(e) => {
                    if let Ok(mut s) = snap.lock() {
                        s.error = Some(e);
                        s.stage = 4;
                    }
                }
            }
            ctx2.request_repaint();
        });
    }

    fn open_dir(&self) {
        let d = self.dir();
        let _ = Command::new("explorer").arg(d).spawn();
    }

    fn open_ide(&self) {
        let exe = self.dir().join("bin").join("antumbra.exe");
        if exe.is_file() {
            let _ = Command::new(&exe).current_dir(self.dir().join("bin")).spawn();
        } else {
            self.open_dir();
        }
    }

    fn pick_folder(&mut self) {
        let mut dlg = rfd::FileDialog::new().set_title("选择 Nocturne Studio 安装位置");
        let cur = self.dir();
        if cur.is_dir() {
            dlg = dlg.set_directory(&cur);
        } else if let Some(parent) = cur.parent() {
            if parent.is_dir() {
                dlg = dlg.set_directory(parent);
            }
        }
        if let Some(p) = dlg.pick_folder() {
            let leaf = p.file_name().map(|f| f.to_string_lossy().to_string());
            // 选中程序目录本身时不要再套一层 NocturneStudio
            if leaf.as_deref() == Some(DIR_NAME) {
                self.dir_text = p.display().to_string();
            } else {
                self.dir_text = p.join(DIR_NAME).display().to_string();
            }
        }
    }

    fn snap_shot(&self) -> Option<Snap> {
        self.snap.as_ref().and_then(|s| s.lock().ok().map(|g| g.clone()))
    }
}

// ---------------------------------------------------------------- 绘制入口

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.t = ctx.input(|i| i.time) as f32;
        if self.emblem.is_none() {
            let img = egui::ColorImage::from_rgba_unmultiplied([128, 128], EMBLEM_RGBA);
            self.emblem = Some(ctx.load_texture(
                "nocturne-emblem",
                img,
                egui::TextureOptions::LINEAR,
            ));
        }

        // 后台做完/失败 → 自动翻页
        if self.page == Page::Progress {
            if let Some(s) = self.snap_shot() {
                if s.finished || s.error.is_some() {
                    self.page = Page::Finish;
                    if s.finished && self.launch_after && !self.launched {
                        self.launched = true;
                        self.open_ide();
                    }
                }
            }
        }

        egui::Panel::top("nocturne_title")
            .exact_size(TITLEBAR_H)
            .frame(egui::Frame::NONE.fill(BG))
            .show(ui, |ui| self.title_bar(ui));
        egui::Panel::bottom("nocturne_footer")
            .exact_size(FOOTER_H)
            .frame(egui::Frame::NONE.fill(BG))
            .show(ui, |ui| self.footer(ui));
        egui::Panel::left("nocturne_rail")
            .exact_size(RAIL_W)
            .frame(egui::Frame::NONE.fill(RAIL))
            .show(ui, |ui| self.rail(ui));

        let central = egui::Frame::NONE
            .fill(BG)
            .inner_margin(Margin {
                left: 40,
                right: 40,
                top: 16,
                bottom: 8,
            });
        egui::CentralPanel::default().frame(central).show(ui, |ui| {
            match self.page {
                Page::Locate => self.p_locate(ui),
                Page::Options => self.p_options(ui),
                Page::Progress => self.p_progress(ui),
                Page::Finish => self.p_finish(ui),
            }
        });

        // 键盘：回车下一步，Esc 退出
        if self.page != Page::Progress {
            if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                self.advance(&ctx);
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.close_requested = true;
            }
        }

        if self.page == Page::Progress || self.emblem.is_none() {
            // 进度页要有活气：转圈与脉冲都靠连续重绘
            ctx.request_repaint_after(Duration::from_millis(40));
        }
        if self.close_requested {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl App {
    /// 回车 / “下一步”共用的推进逻辑。
    fn advance(&mut self, ctx: &egui::Context) {
        match self.page {
            Page::Locate => {
                if self.dir_problem().is_none() {
                    self.page = Page::Options;
                }
            }
            Page::Options => self.start_install(ctx),
            Page::Progress => {}
            Page::Finish => self.close_requested = true,
        }
    }

    // ------------------------------------------------------------ 标题栏

    fn title_bar(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        let painter = ui.painter().clone();

        let drag_rect = Rect::from_min_max(
            rect.min,
            egui::pos2(rect.right() - 100.0, rect.bottom()),
        );
        let drag = ui.interact(
            drag_rect,
            ui.scope_id().with("nocturne_title_drag"),
            egui::Sense::drag(),
        );
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }

        // 左上角小徽记 + 名字
        if let Some(tex) = self.emblem.clone() {
            let r = Rect::from_min_size(egui::pos2(rect.left() + 18.0, rect.top() + 13.0), Vec2::splat(20.0));
            painter.image(
                tex.id(),
                r,
                Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        painter.text(
            egui::pos2(rect.left() + 46.0, rect.center().y),
            Align2::LEFT_CENTER,
            PRODUCT,
            FontId::proportional(12.5),
            MUTED,
        );
        painter.text(
            egui::pos2(rect.left() + 46.0 + 124.0, rect.center().y),
            Align2::LEFT_CENTER,
            "安装程序",
            FontId::proportional(12.5),
            DIM,
        );

        // 右侧窗口按钮。字形别用 ✕ / —：万一系统字体缺这套符号，画出来就是个方框。
        let mut x = rect.right() - 12.0;
        for i in 0..2 {
            let w = 34.0;
            x -= w;
            let r = Rect::from_min_size(egui::pos2(x, rect.top() + 8.0), Vec2::new(w, 30.0));
            let resp = ui.interact(
                r,
                ui.scope_id().with(("nocturne_win_btn", i)),
                egui::Sense::click(),
            );
            let hovered = resp.hovered();
            if hovered {
                let fill = if i == 0 {
                    Color32::from_rgb(0x8e, 0x2f, 0x38)
                } else {
                    CARD_SOFT
                };
                painter.rect_filled(r, CornerRadius::same(7), fill);
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let col = if hovered { TEXT } else { MUTED };
            let c = r.center();
            if i == 0 {
                let k = 5.5;
                painter.line_segment(
                    [
                        egui::pos2(c.x - k, c.y - k),
                        egui::pos2(c.x + k, c.y + k),
                    ],
                    Stroke::new(1.4, col),
                );
                painter.line_segment(
                    [
                        egui::pos2(c.x - k, c.y + k),
                        egui::pos2(c.x + k, c.y - k),
                    ],
                    Stroke::new(1.4, col),
                );
            } else {
                painter.line_segment(
                    [
                        egui::pos2(c.x - 6.0, c.y),
                        egui::pos2(c.x + 6.0, c.y),
                    ],
                    Stroke::new(1.4, col),
                );
            }
            if resp.clicked() {
                if i == 0 {
                    self.close_requested = true;
                } else {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
            }
            x -= 6.0;
        }

        painter.line_segment(
            [
                egui::pos2(rect.left(), rect.bottom() - 0.5),
                egui::pos2(rect.right(), rect.bottom() - 0.5),
            ],
            Stroke::new(1.0, LINE),
        );
    }

    // ------------------------------------------------------------ 左侧步骤栏

    fn rail(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        let painter = ui.painter().clone();

        // 徽记：底下垫一层会呼吸的暗金光晕
        let cx = rect.left() + 26.0 + 52.0;
        let cy = rect.top() + 34.0 + 52.0;
        let pulse = 0.5 + 0.5 * (self.t * 1.1).sin();
        for i in 0..12 {
            let k = i as f32 / 11.0;
            let radius = 62.0 + k * 26.0;
            let a = ((1.0 - k) * (12.0 + 10.0 * pulse)) as u8;
            painter.circle_filled(egui::pos2(cx, cy), radius, Color32::from_rgba_unmultiplied(232, 180, 90, a));
        }
        if let Some(tex) = self.emblem.clone() {
            let r = Rect::from_min_size(egui::pos2(cx - 52.0, cy - 52.0), Vec2::splat(104.0));
            painter.image(
                tex.id(),
                r,
                Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }

        let left = rect.left() + 26.0;
        painter.text(
            egui::pos2(left, rect.top() + 168.0),
            Align2::LEFT_TOP,
            "Nocturne Studio",
            FontId::proportional(20.0),
            TEXT,
        );
        painter.text(
            egui::pos2(left, rect.top() + 198.0),
            Align2::LEFT_TOP,
            "半影纪元 · 语言工具链",
            FontId::proportional(11.5),
            MUTED,
        );

        // 版本小胶囊
        let chip = Rect::from_min_size(
            egui::pos2(left, rect.top() + 224.0),
            Vec2::new(58.0, 21.0),
        );
        painter.rect_filled(chip, CornerRadius::same(6), Color32::from_rgb(0x22, 0x1d, 0x12));
        painter.rect_stroke(
            chip,
            CornerRadius::same(6),
            Stroke::new(1.0, ACCENT_DIM),
            StrokeKind::Inside,
        );
        painter.text(
            chip.center(),
            Align2::CENTER_CENTER,
            format!("v{VERSION}"),
            FontId::proportional(11.0),
            ACCENT,
        );

        painter.line_segment(
            [
                egui::pos2(left, rect.top() + 266.0),
                egui::pos2(rect.right() - 26.0, rect.top() + 266.0),
            ],
            Stroke::new(1.0, LINE),
        );

        // 四步
        let active = self.page as usize;
        for (i, (name, hint)) in STEPS.iter().enumerate() {
            let y = rect.top() + 288.0 + i as f32 * 50.0;
            let on = i == active;
            let done = i < active;
            if on {
                let bar = Rect::from_min_size(egui::pos2(rect.left(), y - 6.0), Vec2::new(3.0, 34.0));
                painter.rect_filled(bar, CornerRadius::same(2), ACCENT);
            }
            painter.text(
                egui::pos2(left, y),
                Align2::LEFT_TOP,
                format!("{:02}", i + 1),
                FontId::monospace(11.0),
                if on {
                    ACCENT
                } else if done {
                    MUTED
                } else {
                    DIM
                },
            );
            painter.text(
                egui::pos2(left + 30.0, y - 1.0),
                Align2::LEFT_TOP,
                name,
                FontId::proportional(13.5),
                if on {
                    TEXT
                } else if done {
                    MUTED
                } else {
                    DIM
                },
            );
            painter.text(
                egui::pos2(left + 30.0, y + 18.0),
                Align2::LEFT_TOP,
                hint,
                FontId::proportional(10.5),
                if on { MUTED } else { DIM },
            );
            if done {
                let c = egui::pos2(rect.right() - 34.0, y + 8.0);
                painter.line_segment(
                    [c + Vec2::new(-3.5, 0.0), c + Vec2::new(-1.0, 3.5)],
                    Stroke::new(1.6, OK),
                );
                painter.line_segment(
                    [c + Vec2::new(-1.0, 3.5), c + Vec2::new(4.5, -4.0)],
                    Stroke::new(1.6, OK),
                );
            }
        }

        // 底部运行环境说明
        let by = rect.bottom() - 46.0;
        let chip_text = if self.elevated {
            "管理员权限 · 整机安装"
        } else {
            "普通权限 · 按用户安装"
        };
        painter.text(
            egui::pos2(left, by),
            Align2::LEFT_TOP,
            chip_text,
            FontId::proportional(10.5),
            if self.elevated { OK } else { ACCENT },
        );
        painter.text(
            egui::pos2(left, by + 18.0),
            Align2::LEFT_TOP,
            format!("{} · 约 30 MB 磁盘", PRODUCT),
            FontId::proportional(10.5),
            DIM,
        );
    }

    // ------------------------------------------------------------ 底部按钮条

    fn footer(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        let painter = ui.painter().clone();
        painter.line_segment(
            [
                egui::pos2(rect.left(), rect.top() + 0.5),
                egui::pos2(rect.right(), rect.top() + 0.5),
            ],
            Stroke::new(1.0, LINE),
        );

        let specs: Vec<(&'static str, f32, Pill, bool)> = match self.page {
            Page::Locate => vec![("退出", 82.0, Pill::Ghost, true), ("下一步", 108.0, Pill::Primary, self.dir_problem().is_none())],
            Page::Options => vec![("上一步", 82.0, Pill::Ghost, true), ("开始安装", 124.0, Pill::Primary, self.snap.is_none())],
            Page::Progress => vec![("安装中…", 108.0, Pill::Ghost, false)],
            Page::Finish => {
                let bad = self.snap_shot().and_then(|s| s.error).is_some();
                if bad {
                    vec![("关闭", 82.0, Pill::Ghost, true), ("重试", 108.0, Pill::Primary, true)]
                } else {
                    vec![("完成", 108.0, Pill::Primary, true)]
                }
            }
        };

        let hint = match self.page {
            Page::Locate => "安装后可直接从开始菜单启动 Nocturne Studio".to_string(),
            Page::Options => "所有选项都可以在安装完成后手动调整".to_string(),
            Page::Progress => {
                let s = self.snap_shot().unwrap_or_default();
                match s.stage {
                    0 => "正在解析安装包…".to_string(),
                    1 => format!("已释放 {}/{} 个文件", s.done_files, s.total_files),
                    2 => "正在注册快捷方式…".to_string(),
                    _ => "正在收尾…".to_string(),
                }
            }
            Page::Finish => {
                let s = self.snap_shot().unwrap_or_default();
                if s.error.is_some() {
                    "安装没有完成，详见右侧说明".to_string()
                } else {
                    self.dir_text.clone()
                }
            }
        };
        painter.text(
            egui::pos2(rect.left() + 34.0, rect.center().y),
            Align2::LEFT_CENTER,
            hint,
            FontId::proportional(11.5),
            DIM,
        );

        let cy = rect.center().y;
        let clicked = button_row(&mut *ui, rect.right() - 30.0, cy, &specs);
        for (i, hit) in clicked.iter().enumerate() {
            if !hit {
                continue;
            }
            match (self.page, i) {
                (Page::Locate, 0) => self.close_requested = true,
                (Page::Locate, 1) => self.advance(&ui.ctx().clone()),
                (Page::Options, 0) => self.page = Page::Locate,
                (Page::Options, 1) => {
                    let ctx = ui.ctx().clone();
                    self.start_install(&ctx)
                }
                (Page::Finish, 0) => {
                    let bad = self.snap_shot().and_then(|s| s.error).is_some();
                    if bad {
                        self.close_requested = true;
                    } else {
                        self.close_requested = true;
                    }
                }
                (Page::Finish, 1) => {
                    // 重试：清掉旧快照再来一遍
                    self.snap = None;
                    self.page = Page::Options;
                }
                _ => {}
            }
        }
    }

    // ------------------------------------------------------------ 页 1：位置

    fn p_locate(&mut self, ui: &mut egui::Ui) {
        heading(ui, "选择安装位置", "编译器、IDE、文件管理器和文档会一起装进这个目录。");

        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("安装目录").size(11.0).color(MUTED));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let browse_w = 92.0;
                let w = (ui.available_width() - browse_w - 8.0).max(200.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.dir_text)
                        .desired_width(w)
                        .margin(Margin::symmetric(10, 8))
                        .font(FontId::proportional(13.0)),
                );
                if ui
                    .add(
                        egui::Button::new(RichText::new("浏览…").size(12.5))
                            .fill(CARD_SOFT)
                            .stroke(Stroke::new(1.0, LINE))
                            .corner_radius(CornerRadius::same(8))
                            .min_size(Vec2::new(browse_w, 34.0)),
                    )
                    .clicked()
                {
                    self.pick_folder();
                }
            });
            ui.add_space(7.0);
            if let Some(problem) = self.dir_problem() {
                ui.label(RichText::new(problem).size(11.0).color(ERR));
            } else if self.already_installed {
                ui.label(
                    RichText::new("这个目录里已有安装：继续会把旧文件整体覆盖为新版。")
                        .size(11.0)
                        .color(ACCENT),
                );
            } else if self.elevated {
                ui.label(
                    RichText::new("默认装在系统程序目录，卸载项对所有用户可见。")
                        .size(11.0)
                        .color(MUTED),
                );
            } else {
                ui.label(
                    RichText::new("未取得管理员权限，只能装到当前用户目录。")
                        .size(11.0)
                        .color(ACCENT),
                );
            }
        });

        ui.add_space(10.0);

        // 三格信息
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 20.0) / 3.0;
            let items = [
                ("载荷", "72 个文件"),
                ("磁盘", "约 30 MB"),
                ("组件", "pnb · antumbra · facula"),
            ];
            for (k, v) in items {
                egui::Frame::NONE
                    .fill(CARD)
                    .stroke(Stroke::new(1.0, LINE))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(13, 10))
                    .show(ui, |ui| {
                        ui.set_width(w - 26.0);
                        ui.label(RichText::new(k).size(10.5).color(DIM));
                        ui.add_space(4.0);
                        ui.label(RichText::new(v).size(11.5).color(MUTED));
                    });
            }
        });

        ui.add_space(10.0);
        ui.label(RichText::new("会装这些").size(10.5).color(MUTED));
        ui.add_space(6.0);
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            let rows = [
                ("pnb", "Penumbra 编译器与字节码运行器"),
                ("antumbra", "图形 IDE：编辑、调试、项目管理"),
                ("facula", "项目文件管理器与快照"),
                ("kc", "Krait 语言工具链"),
            ];
            for (name, desc) in rows {
                ui.horizontal(|ui| {
                    ui.set_width(84.0);
                    ui.label(
                        RichText::new(name)
                            .size(11.5)
                            .font(FontId::monospace(11.5))
                            .color(ACCENT),
                    );
                    ui.add_space(4.0);
                    ui.label(RichText::new(desc).size(11.0).color(MUTED));
                });
                ui.add_space(1.0);
            }
        });
    }

    // ------------------------------------------------------------ 页 2：选项

    fn p_options(&mut self, ui: &mut egui::Ui) {
        heading(ui, "安装选项", "快捷方式和 PATH 都可以跳过，装完再手动配也一样。");

        card(ui, |ui| {
            ui.set_width(ui.available_width());
            option_row(ui, &mut self.shortcuts, "创建桌面快捷方式", "在桌面放一个 Nocturne Studio 图标");
            option_row(ui, &mut self.path_entry, "把 bin 目录加入 PATH", "新开的终端里可以直接用 pnb / kc / molt");
            option_row(ui, &mut self.launch_after, "安装完成后启动 IDE", "省一步：装完直接把 antumbra 拉起来");
        });

        if self.legacy.is_some() {
            ui.add_space(14.0);
            egui::Frame::NONE
                .fill(Color32::from_rgb(0x1b, 0x17, 0x11))
                .stroke(Stroke::new(1.0, ACCENT_DIM))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(16, 14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new("检测到旧的按用户安装")
                            .size(12.0)
                            .color(ACCENT),
                    );
                    ui.add_space(4.0);
                    let p = self.legacy.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
                    ui.label(RichText::new(p).size(10.5).color(DIM));
                    ui.add_space(8.0);
                    ui.checkbox(
                        &mut self.clean_legacy,
                        RichText::new("安装完成后清理旧版本（推荐）").size(12.0).color(TEXT),
                    );
                });
        }

        ui.add_space(14.0);
        ui.label(RichText::new("安装内容").size(11.0).color(MUTED));
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for name in [
                "pnb 编译器",
                "antumbra IDE",
                "facula 文件管理器",
                "kc / Krait",
                "molt 包管理",
                "语言规范",
                "教程与示例",
            ] {
                chip(ui, name);
            }
        });
    }

    // ------------------------------------------------------------ 页 3：进度

    fn p_progress(&mut self, ui: &mut egui::Ui) {
        let s = self.snap_shot().unwrap_or_default();
        let frac = if s.stage == 0 {
            0.02
        } else if s.stage == 1 {
            let r = if s.total_bytes == 0 {
                0.0
            } else {
                (s.done_bytes as f32 / s.total_bytes as f32).clamp(0.0, 1.0)
            };
            0.06 + r * 0.88
        } else if s.stage == 2 {
            0.96
        } else if s.stage >= 3 {
            1.0
        } else {
            0.0
        };

        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("正在安装").size(25.0).color(TEXT).strong());
                ui.add_space(6.0);
                let sub = match s.stage {
                    0 => "解析安装包的载荷目录".to_string(),
                    1 => "把组件写进安装目录".to_string(),
                    2 => "注册快捷方式、PATH 与卸载项".to_string(),
                    _ => "整理收尾".to_string(),
                };
                ui.label(RichText::new(sub).size(12.0).color(MUTED));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{:>3.0}%", frac * 100.0))
                        .size(30.0)
                        .color(ACCENT),
                );
            });
        });

        ui.add_space(18.0);
        bar(ui, frac, ui.available_width());

        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{}/{} 个文件", s.done_files, s.total_files))
                    .size(11.0)
                    .color(MUTED),
            );
            ui.add_space(10.0);
            let cur = if s.current.is_empty() {
                "准备中…".to_string()
            } else {
                shorten(&s.current, 62)
            };
            ui.label(RichText::new(cur).size(11.0).color(DIM));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!(
                        "{:.1} / {:.1} MB",
                        s.done_bytes as f32 / 1048576.0,
                        s.total_bytes as f32 / 1048576.0
                    ))
                    .size(11.0)
                    .color(DIM),
                );
            });
        });

        ui.add_space(20.0);
        // 日志
        egui::Frame::NONE
            .fill(CARD)
            .stroke(Stroke::new(1.0, LINE))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("安装日志").size(10.5).color(DIM));
                ui.add_space(6.0);
                if s.log.is_empty() {
                    ui.label(RichText::new("等待第一步…").size(11.0).color(DIM));
                } else {
                    for line in s.log.iter().rev().take(4).rev() {
                        ui.label(
                            RichText::new(shorten(line, 88))
                                .size(11.0)
                                .font(FontId::monospace(11.0))
                                .color(MUTED),
                        );
                    }
                }
            });

        // 转圈
        ui.add_space(12.0);
        let (r, _) = ui.allocate_exact_size(Vec2::new(18.0, 18.0), egui::Sense::hover());
        let p = ui.painter();
        for i in 0..10 {
            let phase = self.t * 2.6 + i as f32 * 0.32;
            let a = ((phase.sin() * 0.5 + 0.5) * 200.0) as u8;
            let ang = i as f32 * std::f32::consts::TAU / 10.0;
            let c = r.center() + Vec2::new(ang.cos(), ang.sin()) * 6.0;
            p.circle_filled(c, 1.7, Color32::from_rgba_unmultiplied(232, 180, 90, a));
        }
    }

    // ------------------------------------------------------------ 页 4：完成

    fn p_finish(&mut self, ui: &mut egui::Ui) {
        let s = self.snap_shot().unwrap_or_default();
        let bad = s.error.clone();

        ui.add_space(26.0);
        // 大圆徽
        let (r, _) = ui.allocate_exact_size(Vec2::new(74.0, 74.0), egui::Sense::hover());
        let p = ui.painter();
        let c = r.center();
        let col = if bad.is_some() { ERR } else { OK };
        for i in 0..10 {
            let k = i as f32 / 9.0;
            p.circle_filled(
                c,
                38.0 + k * 18.0,
                Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), ((1.0 - k) * 9.0) as u8),
            );
        }
        p.circle_filled(c, 33.0, Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 40));
        p.circle_stroke(c, 33.0, Stroke::new(1.2, col));
        if bad.is_some() {
            p.line_segment(
                [c + Vec2::new(0.0, -11.0), c + Vec2::new(0.0, 4.0)],
                Stroke::new(3.0, col),
            );
            p.circle_filled(c + Vec2::new(0.0, 11.0), 2.2, col);
        } else {
            p.line_segment(
                [c + Vec2::new(-11.0, 1.0), c + Vec2::new(-3.5, 9.0)],
                Stroke::new(3.0, col),
            );
            p.line_segment(
                [c + Vec2::new(-3.5, 9.0), c + Vec2::new(12.0, -8.0)],
                Stroke::new(3.0, col),
            );
        }

        ui.add_space(16.0);
        let title = if bad.is_some() { "安装没有完成" } else { "安装完成" };
        ui.label(RichText::new(title).size(26.0).color(TEXT).strong());
        ui.add_space(8.0);
        if let Some(e) = bad.as_ref() {
            ui.label(
                RichText::new(shorten(&e, 160))
                    .size(12.0)
                    .color(ERR),
            );
            ui.add_space(10.0);
            ui.label(
                RichText::new("常见原因：安装目录不可写、同名程序正在运行、PowerShell 被策略禁用。")
                    .size(11.0)
                    .color(MUTED),
            );
        } else {
            ui.label(
                RichText::new(format!("{PRODUCT} {VERSION} 已就绪。"))
                    .size(12.5)
                    .color(MUTED),
            );
        }

        ui.add_space(20.0);
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("安装目录").size(11.0).color(MUTED));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("打开").size(11.5))
                                .fill(CARD_SOFT)
                                .stroke(Stroke::new(1.0, LINE))
                                .corner_radius(CornerRadius::same(7))
                                .min_size(Vec2::new(58.0, 26.0)),
                        )
                        .clicked()
                    {
                        self.open_dir();
                    }
                });
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new(self.dir_text.clone())
                    .size(11.5)
                    .font(FontId::monospace(11.5))
                    .color(ACCENT),
            );
            if bad.is_none() {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("下一步").size(11.0).color(MUTED));
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("开始菜单 → Nocturne Studio，或终端里跑 pnb --help")
                            .size(11.0)
                            .color(DIM),
                    );
                });
            }
        });

        if bad.is_none() {
            ui.add_space(18.0);
            if ui
                .add(
                    egui::Button::new(
                        RichText::new("启动 Nocturne Studio")
                            .size(13.0)
                            .color(Color32::from_rgb(0x14, 0x10, 0x06)),
                    )
                    .fill(ACCENT)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(9))
                    .min_size(Vec2::new(196.0, 38.0)),
                )
                .clicked()
            {
                self.open_ide();
            }
        }
    }
}

// ---------------------------------------------------------------- 小部件

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pill {
    Primary,
    Ghost,
}

fn draw_pill(
    ui: &mut egui::Ui,
    rect: Rect,
    id: egui::Id,
    label: &str,
    kind: Pill,
    enabled: bool,
) -> bool {
    let resp = ui.interact(
        rect,
        id,
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    let hovered = enabled && resp.hovered();
    let pressed = enabled && resp.is_pointer_button_down_on();
    let (bg, fg, border) = match kind {
        Pill::Primary => {
            let bg = if !enabled {
                Color32::from_rgb(0x3a, 0x32, 0x22)
            } else if pressed {
                ACCENT_PRESS
            } else if hovered {
                ACCENT_HOVER
            } else {
                ACCENT
            };
            (
                bg,
                if enabled {
                    Color32::from_rgb(0x14, 0x10, 0x06)
                } else {
                    Color32::from_rgb(0x86, 0x79, 0x5e)
                },
                Color32::TRANSPARENT,
            )
        }
        Pill::Ghost => (
            if hovered {
                Color32::from_rgb(0x22, 0x22, 0x2c)
            } else {
                Color32::from_rgb(0x16, 0x16, 0x1d)
            },
            if enabled { TEXT } else { DIM },
            LINE,
        ),
    };
    let p = ui.painter();
    if bg != Color32::TRANSPARENT {
        p.rect_filled(rect, CornerRadius::same(9), bg);
    }
    if border != Color32::TRANSPARENT {
        p.rect_stroke(
            rect,
            CornerRadius::same(9),
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
    }
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(13.0),
        fg,
    );
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

fn button_row(
    ui: &mut egui::Ui,
    right: f32,
    cy: f32,
    specs: &[(&str, f32, Pill, bool)],
) -> Vec<bool> {
    let mut clicked = vec![false; specs.len()];
    let mut x = right;
    for i in (0..specs.len()).rev() {
        let (label, w, kind, enabled) = specs[i];
        x -= w;
        let rect = Rect::from_min_size(egui::pos2(x, cy - 18.0), Vec2::new(w, 36.0));
        clicked[i] = draw_pill(ui, rect, ui.scope_id().with(("nocturne_pill", i)), label, kind, enabled);
        x -= 10.0;
    }
    clicked
}

fn heading(ui: &mut egui::Ui, title: &str, sub: &str) {
    ui.label(RichText::new(title).size(24.0).color(TEXT).strong());
    ui.add_space(5.0);
    ui.label(RichText::new(sub).size(11.5).color(MUTED));
    ui.add_space(14.0);
}

fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::NONE
        .fill(CARD)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(18, 16))
        .show(ui, add);
}

fn option_row(ui: &mut egui::Ui, value: &mut bool, title: &str, hint: &str) {
    ui.checkbox(value, RichText::new(title).size(13.0).color(TEXT));
    ui.horizontal(|ui| {
        ui.add_space(26.0);
        ui.label(RichText::new(hint).size(10.5).color(DIM));
    });
    ui.add_space(10.0);
}

fn chip(ui: &mut egui::Ui, label: &str) {
    let galley = ui.painter().layout_no_wrap(
        label.to_string(),
        FontId::proportional(11.0),
        MUTED,
    );
    let size = Vec2::new(galley.size().x + 20.0, 24.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(12), CARD_SOFT);
    p.rect_stroke(
        rect,
        CornerRadius::same(12),
        Stroke::new(1.0, LINE),
        StrokeKind::Inside,
    );
    p.galley(
        rect.center() - galley.size() / 2.0,
        galley,
        MUTED,
    );
    ui.add_space(6.0);
}

fn bar(ui: &mut egui::Ui, frac: f32, width: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 11.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(6), Color32::from_rgb(0x20, 0x20, 0x29));
    p.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0, LINE),
        StrokeKind::Inside,
    );
    let w = (rect.width() * frac.clamp(0.0, 1.0)).max(if frac > 0.0 { 8.0 } else { 0.0 });
    if w > 0.0 {
        let fill = Rect::from_min_size(rect.min, Vec2::new(w, rect.height()));
        p.rect_filled(fill, CornerRadius::same(6), ACCENT);
        // 顶部一道浅高光，让进度条不那么“平”
        let hi = Rect::from_min_size(
            rect.min + Vec2::new(1.0, 1.0),
            Vec2::new((w - 2.0).max(0.0), 2.0),
        );
        p.rect_filled(hi, CornerRadius::same(2), Color32::from_rgba_unmultiplied(255, 236, 200, 90));
    }
}

fn shorten(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        return s.to_string();
    }
    let keep = max.saturating_sub(1);
    let head: String = s.chars().take(keep).collect();
    format!("{head}…")
}

// ---------------------------------------------------------------- 字体与配色

fn style(ctx: &egui::Context) {
    let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(10.0, 6.0);
    style.spacing.interact_size = Vec2::new(28.0, 24.0);

    style.visuals.window_fill = BG;
    style.visuals.panel_fill = BG;
    style.visuals.extreme_bg_color = Color32::from_rgb(0x1c, 0x1c, 0x25);
    style.visuals.faint_bg_color = CARD;
    style.visuals.override_text_color = Some(TEXT);
    style.visuals.selection.bg_fill = Color32::from_rgb(0x45, 0x36, 0x18);
    style.visuals.selection.stroke = Stroke::new(1.0, ACCENT);
    style.visuals.hyperlink_color = ACCENT;

    let w = &mut style.visuals.widgets;
    w.noninteractive.bg_fill = CARD;
    w.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    w.noninteractive.corner_radius = CornerRadius::same(8);
    w.inactive.bg_fill = Color32::from_rgb(0x1e, 0x1e, 0x27);
    w.inactive.weak_bg_fill = CARD;
    w.inactive.bg_stroke = Stroke::new(1.0, LINE);
    w.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    w.inactive.corner_radius = CornerRadius::same(8);
    w.hovered.bg_fill = Color32::from_rgb(0x28, 0x28, 0x34);
    w.hovered.weak_bg_fill = Color32::from_rgb(0x22, 0x22, 0x2c);
    w.hovered.bg_stroke = Stroke::new(1.0, ACCENT_DIM);
    w.hovered.fg_stroke = Stroke::new(1.0, TEXT);
    w.hovered.corner_radius = CornerRadius::same(8);
    w.active.bg_fill = Color32::from_rgb(0x33, 0x2b, 0x18);
    w.active.weak_bg_fill = Color32::from_rgb(0x2c, 0x25, 0x16);
    w.active.bg_stroke = Stroke::new(1.0, ACCENT);
    w.active.fg_stroke = Stroke::new(1.0, TEXT);
    w.active.corner_radius = CornerRadius::same(8);

    style
        .text_styles
        .insert(egui::TextStyle::Body, FontId::proportional(13.0));
    style
        .text_styles
        .insert(egui::TextStyle::Button, FontId::proportional(12.5));
    style
        .text_styles
        .insert(egui::TextStyle::Small, FontId::proportional(11.0));
    style
        .text_styles
        .insert(egui::TextStyle::Monospace, FontId::monospace(12.0));
    style
        .text_styles
        .insert(egui::TextStyle::Heading, FontId::proportional(18.0));
    ctx.set_style_of(egui::Theme::Dark, style);
    ctx.set_style_of(egui::Theme::Light, (*ctx.style_of(egui::Theme::Dark)).clone());
}

fn install_cjk(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    for path in [
        "C:/Windows/Fonts/simhei.ttf",
        "C:/Windows/Fonts/msyh.ttc",
        "C:/Windows/Fonts/simsun.ttc",
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("cjk".to_owned(), FontData::from_owned(bytes).into());
            // 排在默认字体后面：拉丁字母还是 egui 自带字形，中文落到黑体/雅黑
            for fam in [FontFamily::Proportional, FontFamily::Monospace] {
                fonts.families.entry(fam).or_default().push("cjk".to_owned());
            }
            break;
        }
    }
    ctx.set_fonts(fonts);
}

// ---------------------------------------------------------------- 启动

pub fn run() -> Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([WIN_W, WIN_H])
            .with_min_inner_size([WIN_W, WIN_H])
            .with_max_inner_size([WIN_W, WIN_H])
            .with_resizable(false)
            .with_decorations(false)
            .with_title(format!("{PRODUCT} {VERSION} 安装程序"))
            .with_icon(app_icon()),
        ..Default::default()
    };
    eframe::run_native(
        "Nocturne Studio Setup",
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc)) as Box<dyn eframe::App>)),
    )
    .map_err(|e| format!("{e}"))
}








