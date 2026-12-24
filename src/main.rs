#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod core;
mod selftest;

use core::*;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        std::process::exit(cli(&args));
    }
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1240.0, 840.0])
        .with_title(format!("Media Converter v{VERSION}"));
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let _ = eframe::run_native(
        "Media Converter",
        options,
        Box::new(|cc| {
            apply_theme(&cc.egui_ctx);
            setup_fonts(&cc.egui_ctx);
            Ok(Box::new(App::new()))
        }),
    );
}

fn load_window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(include_bytes!("../assets/icon.png")).ok()?;
    let img = img.resize_exact(256, 256, image::imageops::FilterType::Lanczos3).to_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData { rgba: img.into_raw(), width, height })
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "noto-jp".to_string(),
        egui::FontData::from_static(include_bytes!("../assets/NotoSansJP-subset.otf")).into(),
    );
    // Windowsシステムフォントをフォールバックに
    let mut names = vec!["noto-jp".to_string()];
    for (name, file) in [
        ("segoe-ui", "segoeui.ttf"),
        ("yu-gothic", "YuGothR.ttc"),
        ("meiryo", "meiryo.ttc"),
    ] {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
        let path = PathBuf::from(windir).join("Fonts").join(file);
        if let Ok(data) = std::fs::read(&path) {
            if !data.is_empty() {
                fonts
                    .font_data
                    .insert(name.to_string(), egui::FontData::from_owned(data).into());
                names.push(name.to_string());
            }
        }
    }
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        let list = fonts.families.entry(family).or_default();
        for (i, name) in names.iter().enumerate() {
            list.insert(i, name.clone());
        }
    }
    ctx.set_fonts(fonts);
}

// ---------- ダークテーマ（v0.2.0 GUI整備） ----------
const C_BG: egui::Color32 = egui::Color32::from_rgb(23, 25, 29);
const C_SIDEBAR: egui::Color32 = egui::Color32::from_rgb(19, 21, 25);
const C_CARD: egui::Color32 = egui::Color32::from_rgb(32, 36, 43);
const C_CARD_BORDER: egui::Color32 = egui::Color32::from_rgb(52, 59, 70);
const C_TEXT: egui::Color32 = egui::Color32::from_rgb(232, 235, 240);
const C_MUTED: egui::Color32 = egui::Color32::from_rgb(154, 163, 176);
const C_BLUE: egui::Color32 = egui::Color32::from_rgb(46, 124, 246);
const C_RED: egui::Color32 = egui::Color32::from_rgb(229, 72, 77);
const C_GREEN: egui::Color32 = egui::Color32::from_rgb(63, 185, 110);
const C_ORANGE: egui::Color32 = egui::Color32::from_rgb(240, 160, 48);
const C_GRAY_BADGE: egui::Color32 = egui::Color32::from_rgb(130, 140, 155);

/// メインアクセントは青。赤は動画カテゴリーの小さな目印とエラー表示のみ。
fn category_color(kind: MediaKind) -> egui::Color32 {
    match kind {
        MediaKind::Image => C_BLUE,
        MediaKind::Video => C_RED,
    }
}

fn apply_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = C_BG;
    visuals.window_fill = C_CARD;
    visuals.extreme_bg_color = egui::Color32::from_rgb(16, 18, 21);
    visuals.faint_bg_color = egui::Color32::from_rgb(38, 43, 52);
    visuals.selection.bg_fill = C_BLUE;
    visuals.selection.stroke.color = egui::Color32::WHITE;
    visuals.hyperlink_color = C_BLUE;
    visuals.warn_fg_color = C_ORANGE;
    visuals.error_fg_color = C_RED;
    for w in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        w.corner_radius = 8.0.into();
    }
    visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(44, 50, 60);
    visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(56, 64, 76);
    visuals.widgets.active.bg_fill = egui::Color32::from_rgb(66, 76, 90);
    visuals.widgets.noninteractive.bg_stroke =
        egui::Stroke::new(1.0_f32, C_CARD_BORDER);
    ctx.set_visuals(visuals);
    ctx.style_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 7.0);
        style.spacing.button_padding = egui::vec2(12.0, 7.0);
        style.text_styles.insert(
            egui::TextStyle::Body,
            egui::FontId::proportional(14.5),
        );
        style.text_styles.insert(
            egui::TextStyle::Button,
            egui::FontId::proportional(14.5),
        );
        style.text_styles.insert(
            egui::TextStyle::Heading,
            egui::FontId::proportional(22.0),
        );
        style.text_styles.insert(
            egui::TextStyle::Small,
            egui::FontId::proportional(12.0),
        );
    });
}

fn card<R>(
    ui: &mut egui::Ui,
    title: &str,
    accent_color: egui::Color32,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    egui::Frame::default()
        .fill(C_CARD)
        .stroke(egui::Stroke::new(1.0_f32, C_CARD_BORDER))
        .corner_radius(12.0)
        .inner_margin(14.0)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(4.0, 18.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, 2.0, accent_color);
                ui.label(
                    egui::RichText::new(title)
                        .size(16.0)
                        .strong()
                        .color(C_TEXT),
                );
            });
            ui.add_space(6.0);
            add_contents(ui)
        })
        .inner
}

fn badge(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    egui::Frame::default()
        .fill(color.linear_multiply(0.22))
        .stroke(egui::Stroke::new(1.0_f32, color.linear_multiply(0.65)))
        .corner_radius(20.0)
        .inner_margin(egui::Margin::symmetric(9, 2))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(12.0).strong().color(color));
        });
}


fn load_pictogram(
    ctx: &egui::Context,
    name: &str,
    bytes: &[u8],
) -> Option<egui::TextureHandle> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let color = egui::ColorImage::from_rgba_unmultiplied(
        [w as usize, h as usize],
        img.as_raw(),
    );
    Some(ctx.load_texture(name, color, egui::TextureOptions::LINEAR))
}

// ---------- CLI ----------
fn cli(args: &[String]) -> i32 {
    let get_opt = |name: &str| -> Option<String> {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    if args.iter().any(|a| a == "--routes") {
        print!("{}", routes_markdown());
        return 0;
    }
    if args.iter().any(|a| a == "--version") {
        println!("Media Converter v{VERSION}");
        return 0;
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "Media Converter v{VERSION}\n使い方:\n  media-converter                      GUI起動\n  media-converter --selftest <dir>     合成素材で自己テスト\n  media-converter --analyze <file> --format <ext> [--codec auto|h264|h264-lossless|h265|h265-lossless|av1|av1-lossless] [--jxl-method auto|recompression|lossless]\n  media-converter --convert <in> <out> --format <ext> [--codec ...] [--jxl-method ...] [--allow-loss]\n  media-converter --routes             変換経路データベース（監査表）をMarkdownで出力\n  共通: [--ffmpeg-dir <dir>]"
        );
        return 0;
    }
    let ffmpeg_dir = get_opt("--ffmpeg-dir").map(PathBuf::from);
    let engine = match Engine::detect(ffmpeg_dir.as_deref()) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("エラー: {e}");
            return 2;
        }
    };
    let kind_of = |p: &std::path::Path| -> MediaKind {
        let ext = ext_lower(p);
        if ["mp4", "mkv", "webm", "mov", "m4v", "avi", "ts", "m2ts", "mpg", "mpeg", "wmv", "flv", "3gp"]
            .contains(&ext.as_str())
        {
            MediaKind::Video
        } else {
            MediaKind::Image
        }
    };
    let settings_for = |kind: MediaKind| -> Settings {
        let mut s = Settings::default_for(kind);
        if let Some(f) = get_opt("--format") {
            s.out_format = f;
        }
        if let Some(c) = get_opt("--codec") {
            s.video_codec = match c.as_str() {
                "h264" => VideoCodecChoice::H264,
                "h264-lossless" => VideoCodecChoice::H264Lossless,
                "h265" | "hevc" => VideoCodecChoice::H265,
                "h265-lossless" | "hevc-lossless" => VideoCodecChoice::H265Lossless,
                "av1" => VideoCodecChoice::Av1,
                "av1-lossless" => VideoCodecChoice::Av1Lossless,
                _ => VideoCodecChoice::Auto,
            };
        }
        if let Some(m) = get_opt("--jxl-method") {
            s.jxl_method = match m.as_str() {
                "recompression" => JxlMethod::JpegRecompression,
                "lossless" => JxlMethod::Lossless,
                _ => JxlMethod::Auto,
            };
        }
        s
    };
    if let Some(dir) = get_opt("--selftest") {
        let (results, all_ok) = selftest::selftest(&engine, &PathBuf::from(&dir));
        println!(
            "{}",
            serde_json::to_string_pretty(&results).unwrap_or_default()
        );
        eprintln!(
            "自己テスト: {}/{} 成功",
            results.iter().filter(|r| r.ok).count(),
            results.len()
        );
        return if all_ok { 0 } else { 1 };
    }
    if let Some(file) = get_opt("--analyze") {
        let path = PathBuf::from(&file);
        let kind = kind_of(&path);
        let a = analyze(&engine, &path, kind, &settings_for(kind));
        println!("{}", serde_json::to_string_pretty(&a).unwrap_or_default());
        return if a.unsupported.is_some() || a.blocked.is_some() {
            1
        } else {
            0
        };
    }
    if let Some(pos) = args.iter().position(|a| a == "--convert") {
        let (Some(input), Some(output)) = (args.get(pos + 1), args.get(pos + 2)) else {
            eprintln!("--convert <in> <out> が必要です");
            return 2;
        };
        let input = PathBuf::from(input);
        let output = PathBuf::from(output);
        let kind = kind_of(&input);
        let allow = args.iter().any(|a| a == "--allow-loss");
        let cancel = Arc::new(AtomicBool::new(false));
        let report = convert(
            &engine,
            &input,
            &output,
            kind,
            &settings_for(kind),
            allow,
            &cancel,
            &|f, msg| eprintln!("{:.0}% {msg}", f * 100.0),
        );
        println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
        return if report.error.is_none() { 0 } else { 3 };
    }
    eprintln!("不明な引数です。--help を見てください");
    2
}

// ---------- GUI ----------
struct Item {
    path: PathBuf,
    rel: Option<PathBuf>,
    /// フォルダ追加時のルート（複製モードの出力先決定に使う）
    source_root: Option<PathBuf>,
    analysis: Option<Analysis>,
    status: String,
    progress: f32,
    report: Option<Report>,
    output: Option<PathBuf>,
    skip_reason: Option<String>,
}

struct TabState {
    kind: MediaKind,
    items: Vec<Item>,
    settings: Settings,
    output_dir_text: String,
    /// フォルダ追加されたルート一覧（複製モード・対象外コピー用）
    folder_roots: Vec<PathBuf>,
    /// 変換対象外コピーの結果サマリ（表示用）
    copy_summary: String,
}
impl TabState {
    fn new(kind: MediaKind) -> Self {
        TabState {
            kind,
            items: Vec::new(),
            settings: Settings::default_for(kind),
            output_dir_text: String::new(),
            folder_roots: Vec::new(),
            copy_summary: String::new(),
        }
    }
    fn sync_settings(&mut self) {
        self.settings.same_folder = self.settings.output_mode == OutputMode::SameFolder;
        self.settings.output_dir = if self.output_dir_text.trim().is_empty() {
            None
        } else {
            Some(PathBuf::from(self.output_dir_text.trim()))
        };
    }
    fn reanalyze(&mut self, engine: &Engine) {
        self.sync_settings();
        for item in &mut self.items {
            if item.skip_reason.is_some() {
                continue;
            }
            item.analysis = Some(analyze(engine, &item.path, self.kind, &self.settings));
            if item.report.is_none() {
                item.status = "待機中".into();
                item.progress = 0.0;
            }
        }
    }
}

enum Msg {
    Progress(MediaKind, usize, f32, String),
    Done(MediaKind, usize, Report),
    AllDone(MediaKind, String),
}

struct App {
    tab: MediaKind,
    image: TabState,
    video: TabState,
    engine: Option<Engine>,
    engine_error: String,
    ffmpeg_dir_text: String,
    rx: Option<mpsc::Receiver<Msg>>,
    cancel: Arc<AtomicBool>,
    pause: Arc<AtomicBool>,
    running: bool,
    show_permission: bool,
    permission_detail: bool,
    log: String,
    pictograms: Option<(egui::TextureHandle, egui::TextureHandle)>,
}

impl App {
    fn new() -> Self {
        let (engine, engine_error) = match Engine::detect(None) {
            Ok(e) => (Some(e), String::new()),
            Err(e) => (None, e),
        };
        App {
            tab: MediaKind::Image,
            image: TabState::new(MediaKind::Image),
            video: TabState::new(MediaKind::Video),
            engine,
            engine_error,
            ffmpeg_dir_text: String::new(),
            rx: None,
            cancel: Arc::new(AtomicBool::new(false)),
            pause: Arc::new(AtomicBool::new(false)),
            running: false,
            show_permission: false,
            permission_detail: false,
            log: String::new(),
            pictograms: None,
        }
    }
    fn current(&mut self) -> &mut TabState {
        match self.tab {
            MediaKind::Image => &mut self.image,
            MediaKind::Video => &mut self.video,
        }
    }
    fn add_files(&mut self, paths: Vec<PathBuf>) {
        let Some(engine) = self.engine.clone() else {
            self.log = "ffmpegが見つからないため追加できません".into();
            return;
        };
        let tab = self.current();
        for path in paths {
            if tab.items.iter().any(|i| i.path == path) {
                continue;
            }
            tab.items.push(Item {
                path,
                rel: None,
                source_root: None,
                analysis: None,
                status: "待機中".into(),
                progress: 0.0,
                report: None,
                output: None,
                skip_reason: None,
            });
        }
        tab.reanalyze(&engine);
    }
    fn add_folder(&mut self, dir: PathBuf) {
        let Some(engine) = self.engine.clone() else {
            self.log = "ffmpegが見つからないため追加できません".into();
            return;
        };
        let tab = self.current();
        tab.sync_settings();
        // 複製先は元フォルダの隣に作るため元フォルダ内には入らない（再帰増殖なし）。
        // 指定フォルダモードで出力先が元フォルダ内にある場合のみ走査から除外する。
        let exclude = if tab.settings.output_mode == OutputMode::Specified {
            tab.settings.output_dir.clone()
        } else {
            None
        };
        if !tab.folder_roots.contains(&dir) {
            tab.folder_roots.push(dir.clone());
        }
        let scanned = scan_folder(&dir, tab.kind, tab.settings.recursive, exclude.as_deref());
        let mut added = 0;
        let mut skipped = 0;
        for s in scanned {
            if tab.items.iter().any(|i| i.path == s.path) {
                continue;
            }
            if s.supported {
                added += 1;
                tab.items.push(Item {
                    path: s.path,
                    rel: Some(s.rel),
                    source_root: Some(dir.clone()),
                    analysis: None,
                    status: "待機中".into(),
                    progress: 0.0,
                    report: None,
                    output: None,
                    skip_reason: None,
                });
            } else {
                skipped += 1;
                tab.items.push(Item {
                    path: s.path,
                    rel: Some(s.rel),
                    source_root: Some(dir.clone()),
                    analysis: None,
                    status: "スキップ".into(),
                    progress: 0.0,
                    report: None,
                    output: None,
                    skip_reason: Some(s.reason),
                });
            }
        }
        tab.reanalyze(&engine);
        self.log = format!("フォルダから {added} 件追加、非対応 {skipped} 件をスキップとして記録");
    }

    fn start(&mut self, allow_loss: bool) {
        let Some(engine) = self.engine.clone() else {
            return;
        };
        let kind = self.tab;
        let tab = self.current();
        tab.sync_settings();
        let settings = tab.settings.clone();
        // 出力先を事前に解決（衝突判定の競合回避）
        let mut jobs: Vec<(usize, PathBuf, PathBuf)> = Vec::new();
        for (idx, item) in tab.items.iter_mut().enumerate() {
            if item.skip_reason.is_some() {
                continue;
            }
            if let Some(a) = &item.analysis {
                if a.unsupported.is_some() {
                    item.status = "非対応".into();
                    continue;
                }
                if a.blocked.is_some() {
                    item.status = "方式選択が必要".into();
                    continue;
                }
            } else {
                continue;
            }
            if item.report.as_ref().map(|r| r.error.is_none()).unwrap_or(false) {
                continue; // 完了済みは再実行しない
            }
            match resolve_output_ex(
                &item.path,
                item.rel.as_deref(),
                item.source_root.as_deref(),
                kind,
                &settings,
            ) {
                Ok(Some(out)) => {
                    item.output = Some(out.clone());
                    item.status = "待機中".into();
                    item.progress = 0.0;
                    item.report = None;
                    jobs.push((idx, item.path.clone(), out));
                }
                Ok(None) => {
                    item.status = "スキップ（同名）".into();
                }
                Err(e) => {
                    item.status = format!("エラー: {e}");
                }
            }
        }
        // 対象外コピーは複製モード＋構造再現ON＋対象外ONのときのみ
        // （構造OFFでは対象外も自動OFFになるため表示と実挙動が一致）
        let do_copy = settings.output_mode == OutputMode::DuplicateFolder
            && settings.preserve_structure
            && settings.copy_non_targets
            && !tab.folder_roots.is_empty();
        if jobs.is_empty() && !do_copy {
            self.log = "変換対象がありません".into();
            return;
        }
        // 変換対象外コピー用: ルートごとの変換対象rel集合
        let mut copy_tasks: Vec<(PathBuf, PathBuf, std::collections::HashSet<PathBuf>)> =
            Vec::new();
        if do_copy {
            for root in &tab.folder_roots {
                if let Ok(dup) = duplicate_output_root(root, kind, &settings) {
                    let converted: std::collections::HashSet<PathBuf> = tab
                        .items
                        .iter()
                        .filter(|i| {
                            i.source_root.as_deref() == Some(root.as_path())
                                && i.output.is_some()
                                && i.report
                                    .as_ref()
                                    .map(|r| r.error.is_none())
                                    .unwrap_or(true)
                        })
                        .filter_map(|i| i.rel.clone())
                        .collect();
                    copy_tasks.push((root.clone(), dup, converted));
                }
            }
        }
        tab.copy_summary.clear();
        self.cancel.store(false, Ordering::SeqCst);
        self.pause.store(false, Ordering::SeqCst);
        self.running = true;
        let (tx, rx) = mpsc::channel::<Msg>();
        self.rx = Some(rx);
        let queue = Arc::new(Mutex::new(VecDeque::from(jobs)));
        let parallel = settings.parallel.clamp(1, 8);
        let cancel = self.cancel.clone();
        let pause = self.pause.clone();
        std::thread::spawn(move || {
            // 変換対象外も完璧に再現（複製モード＋チェックON時）
            let mut copy_summary = String::new();
            if !copy_tasks.is_empty() {
                let mut lines: Vec<String> = Vec::new();
                for (root, dup, converted) in &copy_tasks {
                    let records = replicate_non_targets(
                        root,
                        dup,
                        settings.recursive,
                        settings.collision,
                        converted,
                        &cancel,
                    );
                    let ok = records
                        .iter()
                        .filter(|r| r.hash_match && r.note.is_empty())
                        .count();
                    let ng = records.len() - ok;
                    lines.push(format!(
                        "変換対象外コピー: {} → {}（{}件コピー・ハッシュ一致{}件{}）",
                        root.display(),
                        dup.display(),
                        records.len(),
                        ok,
                        if ng > 0 {
                            format!("・スキップ/失敗{ng}件")
                        } else {
                            String::new()
                        }
                    ));
                    for r in records.iter().filter(|r| !r.note.is_empty()) {
                        lines.push(format!("　{}: {}", r.input, r.note));
                    }
                }
                copy_summary = lines.join("\n");
            }
            let mut handles = Vec::new();
            for _ in 0..parallel {
                let queue = queue.clone();
                let tx = tx.clone();
                let engine = engine.clone();
                let settings = settings.clone();
                let cancel = cancel.clone();
                let pause = pause.clone();
                handles.push(std::thread::spawn(move || loop {
                    if cancel.load(Ordering::SeqCst) {
                        break;
                    }
                    // 一時停止はファイル境界で効く（実行中の変換は止めない）
                    while pause.load(Ordering::SeqCst) && !cancel.load(Ordering::SeqCst) {
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    }
                    let job = queue.lock().unwrap().pop_front();
                    let Some((idx, input, output)) = job else {
                        break;
                    };
                    let tx2 = tx.clone();
                    let report = convert(
                        &engine,
                        &input,
                        &output,
                        kind,
                        &settings,
                        allow_loss,
                        &cancel,
                        &move |f, msg| {
                            let _ = tx2.send(Msg::Progress(kind, idx, f, msg));
                        },
                    );
                    let _ = tx.send(Msg::Done(kind, idx, report));
                }));
            }
            for h in handles {
                let _ = h.join();
            }
            let _ = tx.send(Msg::AllDone(kind, copy_summary));
        });
    }

    fn poll_messages(&mut self) {
        let Some(rx) = &self.rx else { return };
        let mut done = false;
        while let Ok(msg) = rx.try_recv() {
            match msg {
                Msg::Progress(kind, idx, f, text) => {
                    let tab = match kind {
                        MediaKind::Image => &mut self.image,
                        MediaKind::Video => &mut self.video,
                    };
                    if let Some(item) = tab.items.get_mut(idx) {
                        item.progress = f;
                        item.status = text;
                    }
                }
                Msg::Done(kind, idx, report) => {
                    let tab = match kind {
                        MediaKind::Image => &mut self.image,
                        MediaKind::Video => &mut self.video,
                    };
                    if let Some(item) = tab.items.get_mut(idx) {
                        item.progress = 1.0;
                        item.status = match &report.error {
                            None => format!("完了: {}", report.result),
                            Some(e) => format!("失敗: {e}"),
                        };
                        item.report = Some(report);
                    }
                }
                Msg::AllDone(kind, summary) => {
                    done = true;
                    if !summary.is_empty() {
                        let tab = match kind {
                            MediaKind::Image => &mut self.image,
                            MediaKind::Video => &mut self.video,
                        };
                        tab.copy_summary = summary;
                    }
                }
            }
        }
        if done {
            self.running = false;
            self.rx = None;
            self.log = "変換が終了しました。レポートを保存できます".into();
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.pictograms.is_none() {
            if let (Some(i), Some(v)) = (
                load_pictogram(
                    ctx,
                    "image-pictogram",
                    include_bytes!("../assets/image-pictogram.png"),
                ),
                load_pictogram(
                    ctx,
                    "video-pictogram",
                    include_bytes!("../assets/video-pictogram.png"),
                ),
            ) {
                self.pictograms = Some((i, v));
            }
        }
        self.poll_messages();
        if self.running {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        // ドラッグ＆ドロップ
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if !dropped.is_empty() && !self.running {
            let (dirs, files): (Vec<_>, Vec<_>) =
                dropped.into_iter().partition(|p| p.is_dir());
            for d in dirs {
                self.add_folder(d);
            }
            if !files.is_empty() {
                self.add_files(files);
            }
        }

        // ---------- 左サイドバー（カテゴリー／エンジン） ----------
        egui::SidePanel::left("sidebar")
            .exact_width(224.0)
            .frame(
                egui::Frame::default()
                    .fill(C_SIDEBAR)
                    .inner_margin(14.0),
            )
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new("Media Converter")
                        .size(19.0)
                        .strong()
                        .color(C_TEXT),
                );
                ui.label(
                    egui::RichText::new(format!("v{VERSION} ・ 品質保護優先"))
                        .size(12.0)
                        .color(C_MUTED),
                );
                ui.add_space(14.0);
                ui.label(
                    egui::RichText::new("カテゴリー")
                        .size(12.0)
                        .strong()
                        .color(C_MUTED),
                );
                ui.add_space(4.0);
                for (kind, label, count) in [
                    (MediaKind::Image, "画像変換", self.image.items.len()),
                    (MediaKind::Video, "動画変換", self.video.items.len()),
                ] {
                    let selected = self.tab == kind;
                    let fill = if selected {
                        C_BLUE.linear_multiply(0.32)
                    } else {
                        C_CARD
                    };
                    let text = egui::RichText::new(format!("{label}    {count}件"))
                        .size(16.0)
                        .strong()
                        .color(if selected { C_TEXT } else { C_MUTED });
                    let pictogram = self.pictograms.as_ref().map(|(i, v)| {
                        let tex = match kind {
                            MediaKind::Image => i,
                            MediaKind::Video => v,
                        };
                        egui::Image::from_texture(egui::load::SizedTexture::new(
                            tex.id(),
                            egui::vec2(30.0, 30.0),
                        ))
                    });
                    let btn = match pictogram {
                        Some(img) => egui::Button::image_and_text(img, text),
                        None => egui::Button::new(text),
                    }
                        .fill(fill)
                        .stroke(egui::Stroke::new(
                            1.0_f32,
                            if selected { C_BLUE } else { C_CARD_BORDER },
                        ))
                        .min_size(egui::vec2(ui.available_width(), 50.0));
                    if ui.add(btn).clicked() {
                        self.tab = kind;
                    }
                    ui.add_space(6.0);
                }
                ui.label(
                    egui::RichText::new("画像は青、動画は赤の目印。操作のメイン色は青です。")
                        .size(11.5)
                        .color(C_MUTED),
                );

                ui.add_space(18.0);
                ui.separator();
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new("エンジン")
                        .size(12.0)
                        .strong()
                        .color(C_MUTED),
                );
                ui.add_space(4.0);
                match &self.engine {
                    Some(e) => {
                        ui.horizontal(|ui| {
                            badge(ui, "検出済み", C_GREEN);
                        });
                        ui.label(
                            egui::RichText::new(&e.version).size(12.5).color(C_TEXT),
                        );
                        ui.label(
                            egui::RichText::new(e.ffmpeg.display().to_string())
                                .size(11.5)
                                .color(C_MUTED),
                        );
                    }
                    None => {
                        badge(ui, "未検出", C_RED);
                        ui.label(
                            egui::RichText::new(&self.engine_error)
                                .size(12.0)
                                .color(C_RED),
                        );
                    }
                }
                ui.add_space(8.0);
                match &self.engine {
                    Some(e) if e.cjxl.is_some() => {
                        ui.horizontal(|ui| {
                            badge(ui, "cjxl検出済み", C_GREEN);
                        });
                        if let Some(v) = &e.jxl_version {
                            ui.label(egui::RichText::new(v).size(11.5).color(C_MUTED));
                        }
                        ui.label(
                            egui::RichText::new("JPEG Recompression利用可能")
                                .size(11.5)
                                .color(C_MUTED),
                        );
                    }
                    Some(_) => {
                        badge(ui, "cjxl未検出", C_ORANGE);
                        ui.label(
                            egui::RichText::new(
                                "JPEG→JXLは方式選択が必要になります（通常Losslessへは自動で落としません）",
                            )
                            .size(11.5)
                            .color(C_MUTED),
                        );
                    }
                    None => {}
                }
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new("ffmpegフォルダ（空欄=自動検出）")
                        .size(12.0)
                        .color(C_MUTED),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.ffmpeg_dir_text)
                        .desired_width(ui.available_width()),
                );
                if ui
                    .add(
                        egui::Button::new("再検出")
                            .min_size(egui::vec2(ui.available_width(), 34.0)),
                    )
                    .clicked()
                {
                    let dir = if self.ffmpeg_dir_text.trim().is_empty() {
                        None
                    } else {
                        Some(PathBuf::from(self.ffmpeg_dir_text.trim()))
                    };
                    match Engine::detect(dir.as_deref()) {
                        Ok(e) => {
                            self.log = format!("ffmpeg検出: {}", e.version);
                            self.engine = Some(e);
                            self.engine_error.clear();
                            let engine = self.engine.clone().unwrap();
                            self.image.reanalyze(&engine);
                            self.video.reanalyze(&engine);
                        }
                        Err(e) => {
                            self.engine = None;
                            self.engine_error = e;
                        }
                    }
                }
                ui.add_space(14.0);
                ui.label(
                    egui::RichText::new(
                        "損失・非可逆・判定不能の変換は、明示許可なしに実行しません。元ファイルは変更しません。",
                    )
                    .size(11.5)
                    .color(C_MUTED),
                );
            });

        // ---------- 下部アクションバー ----------
        egui::TopBottomPanel::bottom("action_bar")
            .frame(
                egui::Frame::default()
                    .fill(C_SIDEBAR)
                    .inner_margin(12.0),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let can_start = !self.running && self.engine.is_some();
                    let start_btn = egui::Button::new(
                        egui::RichText::new("変換開始")
                            .size(16.0)
                            .strong()
                            .color(egui::Color32::WHITE),
                    )
                    .fill(C_BLUE)
                    .min_size(egui::vec2(170.0, 42.0));
                    if ui.add_enabled(can_start, start_btn).clicked() {
                        let needs = self.current().items.iter().any(|i| {
                            i.analysis
                                .as_ref()
                                .map(|a| a.needs_permission && a.unsupported.is_none())
                                .unwrap_or(false)
                                && i.report
                                    .as_ref()
                                    .map(|r| r.error.is_some())
                                    .unwrap_or(true)
                        });
                        if needs {
                            self.show_permission = true;
                        } else {
                            self.start(false);
                        }
                    }
                    if ui
                        .add_enabled(
                            self.running,
                            egui::Button::new(
                                if self.pause.load(Ordering::SeqCst) {
                                    "再開"
                                } else {
                                    "一時停止（ファイル境界）"
                                },
                            )
                            .min_size(egui::vec2(0.0, 42.0)),
                        )
                        .clicked()
                    {
                        let cur = self.pause.load(Ordering::SeqCst);
                        self.pause.store(!cur, Ordering::SeqCst);
                    }
                    if ui
                        .add_enabled(
                            self.running,
                            egui::Button::new("キャンセル")
                                .min_size(egui::vec2(0.0, 42.0)),
                        )
                        .clicked()
                    {
                        self.cancel.store(true, Ordering::SeqCst);
                        self.log =
                            "キャンセル中…（不完全な出力は削除されます）".into();
                    }
                    if ui
                        .add_enabled(
                            can_start,
                            egui::Button::new("失敗のみ再実行")
                                .min_size(egui::vec2(0.0, 42.0)),
                        )
                        .clicked()
                    {
                        for item in &mut self.current().items {
                            if item
                                .report
                                .as_ref()
                                .map(|r| r.error.is_some())
                                .unwrap_or(false)
                            {
                                item.report = None;
                                item.status = "待機中".into();
                            }
                        }
                        let needs = self.current().items.iter().any(|i| {
                            i.analysis
                                .as_ref()
                                .map(|a| a.needs_permission && a.unsupported.is_none())
                                .unwrap_or(false)
                                && i.report.is_none()
                        });
                        if needs {
                            self.show_permission = true;
                        } else {
                            self.start(false);
                        }
                    }
                    if ui
                        .add(
                            egui::Button::new("レポート保存（JSON）")
                                .min_size(egui::vec2(0.0, 42.0)),
                        )
                        .clicked()
                    {
                        let reports: Vec<&Report> = self
                            .current()
                            .items
                            .iter()
                            .filter_map(|i| i.report.as_ref())
                            .collect();
                        if reports.is_empty() {
                            self.log = "保存するレポートがありません".into();
                        } else if let Some(path) = rfd::FileDialog::new()
                            .set_file_name("media-converter-report.json")
                            .save_file()
                        {
                            match serde_json::to_string_pretty(&reports) {
                                Ok(json) => match std::fs::write(&path, json) {
                                    Ok(_) => {
                                        self.log =
                                            format!("レポート保存: {}", path.display())
                                    }
                                    Err(e) => {
                                        self.log = format!("レポート保存失敗: {e}")
                                    }
                                },
                                Err(e) => {
                                    self.log = format!("レポート生成失敗: {e}")
                                }
                            }
                        }
                    }
                });
                if !self.log.is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(&self.log).size(12.5).color(C_MUTED),
                    );
                }
            });

        // ---------- メイン ----------
        egui::CentralPanel::default()
            .frame(
                egui::Frame::default()
                    .fill(C_BG)
                    .inner_margin(16.0),
            )
            .show(ctx, |ui| {
                let kind = self.tab;
                let running = self.running;
                let engine = self.engine.clone();
                let mut settings_changed = false;

                ui.horizontal(|ui| {
                    if let Some((i, v)) = &self.pictograms {
                        let tex = match kind {
                            MediaKind::Image => i,
                            MediaKind::Video => v,
                        };
                        ui.add(egui::Image::from_texture(
                            egui::load::SizedTexture::new(
                                tex.id(),
                                egui::vec2(30.0, 30.0),
                            ),
                        ));
                    }
                    ui.heading(match kind {
                        MediaKind::Image => "画像変換",
                        MediaKind::Video => "動画変換",
                    });
                });
                ui.label(
                    egui::RichText::new(match kind {
                        MediaKind::Image => {
                            "PNG / JPG / WebP / GIF / BMP / TIFF / AVIF / JXL。変換前に損失を分析します。"
                        }
                        MediaKind::Video => {
                            "MP4 / MKV / WebM / MOV。可能な限りRemuxし、コーデック変換は許可後に実行します。"
                        }
                    })
                    .color(C_MUTED),
                );
                ui.add_space(10.0);

                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // ① 入力
                        card(ui, "① 入力", C_BLUE, |ui| {
                            let tab = self.current();
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(
                                        !running,
                                        egui::Button::new("ファイル追加")
                                            .min_size(egui::vec2(130.0, 38.0)),
                                    )
                                    .clicked()
                                {
                                    if let Some(files) =
                                        rfd::FileDialog::new().pick_files()
                                    {
                                        for path in files {
                                            if !tab.items.iter().any(|i| i.path == path)
                                            {
                                                tab.items.push(Item {
                                                    path,
                                                    rel: None,
                                                    source_root: None,
                                                    analysis: None,
                                                    status: "待機中".into(),
                                                    progress: 0.0,
                                                    report: None,
                                                    output: None,
                                                    skip_reason: None,
                                                });
                                            }
                                        }
                                        settings_changed = true;
                                    }
                                }
                                if ui
                                    .add_enabled(
                                        !running,
                                        egui::Button::new("フォルダ追加")
                                            .min_size(egui::vec2(130.0, 38.0)),
                                    )
                                    .clicked()
                                {
                                    if let Some(dir) =
                                        rfd::FileDialog::new().pick_folder()
                                    {
                                        tab.sync_settings();
                                        let exclude = if tab.settings.output_mode
                                            == OutputMode::Specified
                                        {
                                            tab.settings.output_dir.clone()
                                        } else {
                                            None
                                        };
                                        if !tab.folder_roots.contains(&dir) {
                                            tab.folder_roots.push(dir.clone());
                                        }
                                        for s in scan_folder(
                                            &dir,
                                            tab.kind,
                                            tab.settings.recursive,
                                            exclude.as_deref(),
                                        ) {
                                            if tab.items.iter().any(|i| i.path == s.path)
                                            {
                                                continue;
                                            }
                                            tab.items.push(Item {
                                                path: s.path,
                                                rel: Some(s.rel),
                                                source_root: Some(dir.clone()),
                                                analysis: None,
                                                status: if s.supported {
                                                    "待機中".into()
                                                } else {
                                                    "スキップ".into()
                                                },
                                                progress: 0.0,
                                                report: None,
                                                output: None,
                                                skip_reason: if s.supported {
                                                    None
                                                } else {
                                                    Some(s.reason)
                                                },
                                            });
                                        }
                                        settings_changed = true;
                                    }
                                }
                                if ui
                                    .add_enabled(
                                        !running,
                                        egui::Button::new("クリア")
                                            .min_size(egui::vec2(90.0, 38.0)),
                                    )
                                    .clicked()
                                {
                                    tab.items.clear();
                                    tab.folder_roots.clear();
                                    tab.copy_summary.clear();
                                }
                                ui.separator();
                                ui.checkbox(
                                    &mut tab.settings.recursive,
                                    "サブフォルダも検索",
                                );
                                // 依存関係: 構造再現は常時オンオフ可能で、
                                // OFFにすると対象外も自動OFF。対象外をONに
                                // すると構造再現も自動ON。どちらも
                                // グレーアウトしない。
                                let mut preserve = tab.settings.preserve_structure;
                                if ui
                                    .checkbox(&mut preserve, "フォルダ構造を再現")
                                    .changed()
                                {
                                    tab.settings.set_preserve_structure(preserve);
                                }
                                let mut copy_non = tab.settings.copy_non_targets;
                                if ui
                                    .checkbox(&mut copy_non, "変換対象外も完璧に再現")
                                    .changed()
                                {
                                    tab.settings.set_copy_non_targets(copy_non);
                                }
                            });
                            if tab.settings.copy_non_targets {
                                ui.label(
                                    egui::RichText::new(
                                        "「元のフォルダを複製して出力」のとき、変換対象外のファイルと空フォルダも構造ごとそのままコピーします。",
                                    )
                                    .size(12.0)
                                    .color(C_MUTED),
                                );
                            }
                            ui.label(
                                egui::RichText::new(
                                    "ファイルやフォルダをこのウィンドウへドラッグ＆ドロップしても追加できます。",
                                )
                                .size(12.0)
                                .color(C_MUTED),
                            );
                        });
                        ui.add_space(12.0);

                        // ② 出力設定
                        card(ui, "② 出力設定", C_BLUE, |ui| {
                            let tab = self.current();
                            ui.horizontal(|ui| {
                                ui.label("出力形式:");
                                let formats: &[&str] = match kind {
                                    MediaKind::Image => IMAGE_OUT_FORMATS,
                                    MediaKind::Video => VIDEO_OUT_FORMATS,
                                };
                                egui::ComboBox::from_id_salt("out_format")
                                    .selected_text(
                                        tab.settings.out_format.to_uppercase(),
                                    )
                                    .show_ui(ui, |ui| {
                                        for f in formats {
                                            if ui
                                                .selectable_value(
                                                    &mut tab.settings.out_format,
                                                    f.to_string(),
                                                    f.to_uppercase(),
                                                )
                                                .changed()
                                            {
                                                settings_changed = true;
                                            }
                                        }
                                    });
                                if kind == MediaKind::Video {
                                    ui.separator();
                                    ui.label("映像コーデック:");
                                    egui::ComboBox::from_id_salt("video_codec")
                                        .selected_text(
                                            tab.settings.video_codec.label(),
                                        )
                                        .show_ui(ui, |ui| {
                                            for c in [
                                                VideoCodecChoice::Auto,
                                                VideoCodecChoice::H264,
                                                VideoCodecChoice::H264Lossless,
                                                VideoCodecChoice::H265,
                                                VideoCodecChoice::H265Lossless,
                                                VideoCodecChoice::Av1,
                                                VideoCodecChoice::Av1Lossless,
                                            ] {
                                                if ui
                                                    .selectable_value(
                                                        &mut tab.settings.video_codec,
                                                        c,
                                                        c.label(),
                                                    )
                                                    .changed()
                                                {
                                                    settings_changed = true;
                                                }
                                            }
                                        });
                                    ui.label(
                                        egui::RichText::new(
                                            "自動=可能な限りストリームコピー。Losslessは画素完全一致（容量増加の可能性あり）",
                                        )
                                        .size(12.0)
                                        .color(C_MUTED),
                                    );
                                }
                            });
                            if kind == MediaKind::Image
                                && tab.settings.out_format == "jxl"
                            {
                                ui.horizontal(|ui| {
                                    ui.label("JXL変換方式:");
                                    egui::ComboBox::from_id_salt("jxl_method")
                                        .selected_text(tab.settings.jxl_method.label())
                                        .show_ui(ui, |ui| {
                                            for m in [
                                                JxlMethod::Auto,
                                                JxlMethod::JpegRecompression,
                                                JxlMethod::Lossless,
                                            ] {
                                                if ui
                                                    .selectable_value(
                                                        &mut tab.settings.jxl_method,
                                                        m,
                                                        m.label(),
                                                    )
                                                    .changed()
                                                {
                                                    settings_changed = true;
                                                }
                                            }
                                        });
                                });
                                ui.label(
                                    egui::RichText::new(
                                        "JPEG入力はRecompression（可逆トランスコード、元JPEG復元可能）を最優先します。使えない場合は通常Losslessへ勝手に落とさず、方式選択を求めます。",
                                    )
                                    .size(12.0)
                                    .color(C_MUTED),
                                );
                            }
                            ui.horizontal(|ui| {
                                ui.label("出力先:");
                                for mode in [
                                    OutputMode::Specified,
                                    OutputMode::SameFolder,
                                    OutputMode::DuplicateFolder,
                                ] {
                                    ui.radio_value(
                                        &mut tab.settings.output_mode,
                                        mode,
                                        mode.label(),
                                    );
                                }
                            });
                            if tab.settings.output_mode == OutputMode::DuplicateFolder {
                                ui.label(
                                    egui::RichText::new(match kind {
                                        MediaKind::Image => {
                                            "元フォルダの隣に「{元フォルダ名} {拡張子}」（例: ABC123 jxl）を作り、構造を再現して出力します。単体ファイルは親フォルダを元フォルダとみなします。"
                                        }
                                        MediaKind::Video => {
                                            "元フォルダの隣に「{元フォルダ名} {拡張子} {コーデック}」（例: ABC123 mp4 H.265）を作り、構造を再現して出力します。コーデック自動時は拡張子のみ。単体ファイルは親フォルダを元フォルダとみなします。"
                                        }
                                    })
                                    .size(12.0)
                                    .color(C_MUTED),
                                );
                            }
                            ui.horizontal(|ui| {
                                ui.label("指定フォルダ:");
                                ui.add_enabled(
                                    tab.settings.output_mode == OutputMode::Specified,
                                    egui::TextEdit::singleline(
                                        &mut tab.output_dir_text,
                                    )
                                    .desired_width(320.0),
                                );
                                if ui
                                    .add_enabled(
                                        tab.settings.output_mode
                                            == OutputMode::Specified,
                                        egui::Button::new("選択"),
                                    )
                                    .clicked()
                                {
                                    if let Some(dir) =
                                        rfd::FileDialog::new().pick_folder()
                                    {
                                        tab.output_dir_text =
                                            dir.to_string_lossy().to_string();
                                    }
                                }
                                if ui.button("開く").clicked() {
                                    let dir = match tab.settings.output_mode {
                                        OutputMode::SameFolder => {
                                            tab.items.first().and_then(|i| {
                                                i.path
                                                    .parent()
                                                    .map(|p| p.to_path_buf())
                                            })
                                        }
                                        OutputMode::DuplicateFolder => tab
                                            .folder_roots
                                            .first()
                                            .and_then(|r| {
                                                duplicate_output_root(
                                                    r,
                                                    kind,
                                                    &tab.settings,
                                                )
                                                .ok()
                                            })
                                            .or_else(|| {
                                                tab.items.first().and_then(|i| {
                                                    i.path.parent().and_then(|par| {
                                                        duplicate_output_root(
                                                            par,
                                                            kind,
                                                            &tab.settings,
                                                        )
                                                        .ok()
                                                    })
                                                })
                                            }),
                                        OutputMode::Specified => {
                                            if tab.output_dir_text.trim().is_empty() {
                                                None
                                            } else {
                                                Some(PathBuf::from(
                                                    tab.output_dir_text.trim(),
                                                ))
                                            }
                                        }
                                    };
                                    if let Some(dir) = dir {
                                        let _ = std::process::Command::new("explorer")
                                            .arg(dir)
                                            .spawn();
                                    }
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label("同名ファイル:");
                                ui.radio_value(
                                    &mut tab.settings.collision,
                                    Collision::Rename,
                                    "連番",
                                );
                                ui.radio_value(
                                    &mut tab.settings.collision,
                                    Collision::Skip,
                                    "スキップ",
                                );
                                ui.radio_value(
                                    &mut tab.settings.collision,
                                    Collision::Overwrite,
                                    "上書き（元ファイル除く）",
                                );
                                ui.separator();
                                ui.label("同時実行数:");
                                ui.add(egui::Slider::new(
                                    &mut tab.settings.parallel,
                                    1..=8,
                                ));
                            });
                        });
                        ui.add_space(12.0);

                        // ③ 品質の詳細設定
                        card(ui, "③ 品質の詳細設定", C_BLUE, |ui| {
                            let tab = self.current();
                            if kind == MediaKind::Image {
                                ui.horizontal(|ui| {
                                    ui.label("JPG品質:");
                                    ui.add(egui::Slider::new(
                                        &mut tab.settings.jpg_quality,
                                        50..=100,
                                    ));
                                    ui.checkbox(
                                        &mut tab.settings.bg_white,
                                        "透過→JPGの背景を白にする（OFF=黒）",
                                    );
                                    if ui.button("背景色を分析に反映").clicked() {
                                        settings_changed = true;
                                    }
                                });
                                ui.label(
                                    egui::RichText::new(
                                        "WebPはロスレス、JXLは方式選択（JPEGはRecompression優先）、AVIFは高品質CRF12。解像度は変更しません。同一形式はコピー（再エンコードなし）です。",
                                    )
                                    .size(12.0)
                                    .color(C_MUTED),
                                );
                            } else {
                                ui.horizontal(|ui| {
                                    ui.label("H.264 CRF:");
                                    ui.add(egui::Slider::new(
                                        &mut tab.settings.crf_h264,
                                        10..=32,
                                    ));
                                    ui.label("H.265 CRF:");
                                    ui.add(egui::Slider::new(
                                        &mut tab.settings.crf_h265,
                                        10..=36,
                                    ));
                                    ui.label("AV1 CRF:");
                                    ui.add(egui::Slider::new(
                                        &mut tab.settings.crf_av1,
                                        15..=45,
                                    ));
                                });
                                ui.label(
                                    egui::RichText::new(
                                        "既定 CRF18/20/28（LosslessモードではCRF不使用）。解像度・フレームレートは変更しません。音声は可能な限りコピー、可逆音声はALAC、不可ならAAC 320k（WebMはOpus 256k）。",
                                    )
                                    .size(12.0)
                                    .color(C_MUTED),
                                );
                            }
                        });
                        ui.add_space(12.0);

                        if settings_changed {
                            if let Some(engine) = &engine {
                                self.current().reanalyze(engine);
                            }
                        }

                        // ④ キュー
                        card(ui, "④ キューと損失分析", C_BLUE, |ui| {
                            let tab = self.current();
                            let total = tab.items.len();
                            let done = tab
                                .items
                                .iter()
                                .filter(|i| {
                                    i.report
                                        .as_ref()
                                        .map(|r| r.error.is_none())
                                        .unwrap_or(false)
                                })
                                .count();
                            let failed = tab
                                .items
                                .iter()
                                .filter(|i| {
                                    i.report
                                        .as_ref()
                                        .map(|r| r.error.is_some())
                                        .unwrap_or(false)
                                })
                                .count();
                            let warn = tab
                                .items
                                .iter()
                                .filter(|i| {
                                    i.analysis
                                        .as_ref()
                                        .map(|a| {
                                            a.needs_permission
                                                && a.unsupported.is_none()
                                        })
                                        .unwrap_or(false)
                                })
                                .count();
                            ui.horizontal(|ui| {
                                badge(ui, &format!("全{total}件"), C_GRAY_BADGE);
                                badge(ui, &format!("完了{done}件"), C_GREEN);
                                if warn > 0 {
                                    badge(
                                        ui,
                                        &format!("許可が必要{warn}件"),
                                        C_ORANGE,
                                    );
                                }
                                if failed > 0 {
                                    badge(ui, &format!("失敗{failed}件"), C_RED);
                                }
                            });
                            if !tab.copy_summary.is_empty() {
                                ui.add_space(6.0);
                                ui.label(
                                    egui::RichText::new(&tab.copy_summary)
                                        .size(12.0)
                                        .color(C_MUTED),
                                );
                            }
                            ui.add_space(6.0);
                            if tab.items.is_empty() {
                                ui.label(
                                    egui::RichText::new(
                                        "まだファイルがありません。①から追加するか、ドラッグ＆ドロップしてください。",
                                    )
                                    .color(C_MUTED),
                                );
                            }
                            egui::ScrollArea::vertical()
                                .max_height(320.0)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    for item in &tab.items {
                                        let name = item
                                            .path
                                            .file_name()
                                            .map(|n| n.to_string_lossy().to_string())
                                            .unwrap_or_default();
                                        egui::Frame::default()
                                            .fill(egui::Color32::from_rgb(26, 30, 37))
                                            .stroke(egui::Stroke::new(
                                                1.0_f32,
                                                C_CARD_BORDER,
                                            ))
                                            .corner_radius(10.0)
                                            .inner_margin(10.0)
                                            .show(ui, |ui| {
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label(
                                                        egui::RichText::new(&name)
                                                            .strong()
                                                            .color(C_TEXT),
                                                    );
                                                    if let Some(reason) =
                                                        &item.skip_reason
                                                    {
                                                        badge(
                                                            ui,
                                                            &format!(
                                                                "スキップ: {reason}"
                                                            ),
                                                            C_GRAY_BADGE,
                                                        );
                                                    } else if let Some(a) =
                                                        &item.analysis
                                                    {
                                                        if let Some(u) =
                                                            &a.unsupported
                                                        {
                                                            badge(
                                                                ui,
                                                                &format!(
                                                                    "非対応: {u}"
                                                                ),
                                                                C_RED,
                                                            );
                                                        } else if let Some(b) =
                                                            &a.blocked
                                                        {
                                                            badge(
                                                                ui,
                                                                &format!(
                                                                    "方式選択が必要: {b}"
                                                                ),
                                                                C_ORANGE,
                                                            );
                                                        } else {
                                                            ui.label(
                                                                egui::RichText::new(
                                                                    &a.summary,
                                                                )
                                                                .color(C_MUTED),
                                                            );
                                                            badge(
                                                                ui,
                                                                &a.losses_label(),
                                                                if a.needs_permission
                                                                {
                                                                    C_ORANGE
                                                                } else {
                                                                    C_GREEN
                                                                },
                                                            );
                                                        }
                                                    }
                                                    badge(
                                                        ui,
                                                        &item.status,
                                                        C_BLUE,
                                                    );
                                                });
                                                if tab.settings.output_mode
                                                    == OutputMode::DuplicateFolder
                                                    && item.skip_reason.is_none()
                                                {
                                                    if let Ok(Some(planned)) =
                                                        resolve_output_ex(
                                                            &item.path,
                                                            item.rel.as_deref(),
                                                            item.source_root
                                                                .as_deref(),
                                                            kind,
                                                            &tab.settings,
                                                        )
                                                    {
                                                        ui.label(
                                                            egui::RichText::new(
                                                                format!(
                                                                    "出力先: {}",
                                                                    planned
                                                                        .display()
                                                                ),
                                                            )
                                                            .size(12.0)
                                                            .color(C_MUTED),
                                                        );
                                                    }
                                                }
                                                if item.progress > 0.0
                                                    && item.progress < 1.0
                                                {
                                                    ui.add(
                                                        egui::ProgressBar::new(
                                                            item.progress,
                                                        )
                                                        .fill(C_BLUE)
                                                        .show_percentage(),
                                                    );
                                                }
                                                if let Some(a) = &item.analysis {
                                                    if a.unsupported.is_none() {
                                                        ui.collapsing(
                                                            format!("詳細: {name}"),
                                                            |ui| {
                                                                ui.label(format!(
                                                                    "変換方式: {}",
                                                                    a.method
                                                                ));
                                                                for d in &a.dims {
                                                                    ui.label(format!(
                                                                        "・{}: {} → {}［{}］",
                                                                        d.name,
                                                                        d.before,
                                                                        d.after,
                                                                        d.status
                                                                    ));
                                                                }
                                                                if let Some(r) =
                                                                    &item.report
                                                                {
                                                                    ui.separator();
                                                                    ui.label(format!(
                                                                        "検証結果: {}",
                                                                        r.result
                                                                    ));
                                                                    if !r.size_comparison
                                                                        .is_empty()
                                                                    {
                                                                        ui.label(format!(
                                                                            "サイズ: {}",
                                                                            r.size_comparison
                                                                        ));
                                                                    }
                                                                    if let Some(pm) =
                                                                        r.pixel_match
                                                                    {
                                                                        ui.label(format!(
                                                                            "画素一致: {}",
                                                                            if pm {
                                                                                "一致"
                                                                            } else {
                                                                                "不一致"
                                                                            }
                                                                        ));
                                                                    }
                                                                    if let Some(or) =
                                                                        r.original_restored
                                                                    {
                                                                        ui.label(format!(
                                                                            "元JPEG完全復元: {}",
                                                                            if or {
                                                                                "一致（SHA256）"
                                                                            } else {
                                                                                "不一致"
                                                                            }
                                                                        ));
                                                                    }
                                                                    if !r
                                                                        .verification_details
                                                                        .is_empty()
                                                                    {
                                                                        ui.label(
                                                                            "検証内訳（項目別）:",
                                                                        );
                                                                        for d in &r
                                                                            .verification_details
                                                                        {
                                                                            ui.label(
                                                                                format!(
                                                                                    "・{}: {} → {}［{}］",
                                                                                    d.item,
                                                                                    d.input,
                                                                                    d.output,
                                                                                    d.verdict
                                                                                ),
                                                                            );
                                                                        }
                                                                    }
                                                                    if !r.kept.is_empty()
                                                                    {
                                                                        ui.label(format!(
                                                                            "保持: {}",
                                                                            r.kept.join(
                                                                                " / ",
                                                                            )
                                                                        ));
                                                                    }
                                                                    if !r.lost.is_empty()
                                                                    {
                                                                        ui.label(format!(
                                                                            "喪失: {}",
                                                                            r.lost.join(
                                                                                " / ",
                                                                            )
                                                                        ));
                                                                    }
                                                                    if !r
                                                                        .unverified
                                                                        .is_empty()
                                                                    {
                                                                        ui.label(format!(
                                                                            "未検証: {}",
                                                                            r.unverified
                                                                                .join(
                                                                                    " / ",
                                                                                )
                                                                        ));
                                                                    }
                                                                }
                                                            },
                                                        );
                                                    }
                                                }
                                            });
                                        ui.add_space(8.0);
                                    }
                                });
                        });
                    });
            });

        // ---------- 許可ゲート ----------
        if self.show_permission {
            let mut open = true;
            let mut approve = false;
            let mut cancel = false;
            let mut groups: Vec<(String, usize, String)> = Vec::new();
            let mut details: Vec<String> = Vec::new();
            for item in &self.current().items {
                if let Some(a) = &item.analysis {
                    if a.needs_permission && a.unsupported.is_none() && item.report.is_none()
                    {
                        if let Some(g) = groups.iter_mut().find(|g| g.0 == a.signature)
                        {
                            g.1 += 1;
                        } else {
                            groups.push((
                                a.signature.clone(),
                                1,
                                format!("{}（{}）", a.summary, a.losses_label()),
                            ));
                        }
                        details.push(format!(
                            "{}: {}",
                            item.path.display(),
                            a.losses_label()
                        ));
                    }
                }
            }
            egui::Window::new("変換前の確認（品質損失の許可）")
                .open(&mut open)
                .collapsible(false)
                .resizable(true)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        badge(ui, "要許可", C_ORANGE);
                        ui.label(
                            "以下の変換では情報損失が発生します。許可した場合のみ実行します。",
                        );
                    });
                    ui.add_space(6.0);
                    for (_, count, desc) in &groups {
                        ui.label(format!("・{desc} × {count}件"));
                    }
                    ui.checkbox(&mut self.permission_detail, "詳細情報を確認（ファイル別）");
                    if self.permission_detail {
                        egui::ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                            for d in &details {
                                ui.label(d);
                            }
                        });
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("変換を許可して実行")
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(C_BLUE)
                                .min_size(egui::vec2(190.0, 40.0)),
                            )
                            .clicked()
                        {
                            approve = true;
                        }
                        if ui
                            .add(
                                egui::Button::new("変換をキャンセル")
                                    .min_size(egui::vec2(160.0, 40.0)),
                            )
                            .clicked()
                        {
                            cancel = true;
                        }
                    });
                });
            if approve {
                self.show_permission = false;
                self.start(true);
            } else if cancel || !open {
                self.show_permission = false;
                self.log = "変換をキャンセルしました（許可されていません）".into();
            }
        }
    }
}
