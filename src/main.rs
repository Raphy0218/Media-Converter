#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod core;
mod i18n;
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

/// Windows標準フォントのフォールバック候補（名前, ファイル名候補）。
/// 実ファイル名は環境で .ttf/.ttc が異なる場合があるため候補を複数持つ
/// （例: Nirmala UI は実機で Nirmala.ttc。v0.5.0 は Nirmala.ttf のみ探して
/// 見つからず、ヒンディー語が豆腐になった）。
const FALLBACK_FONTS: &[(&str, &[&str])] = &[
    ("segoe-ui", &["segoeui.ttf"]),
    ("yu-gothic", &["YuGothR.ttc"]),
    ("meiryo", &["meiryo.ttc"]),
    ("malgun", &["malgun.ttf"]),
    ("ms-yahei", &["msyh.ttc"]),
    ("ms-jhenghei", &["msjh.ttc"]),
    ("leelawadee", &["LeelawUI.ttf", "leelawui.ttf"]),
    ("nirmala", &["Nirmala.ttc", "Nirmala.ttf", "NirmalaB.ttc"]),
    ("mangal", &["mangal.ttf", "mangalb.ttf"]),
    ("tahoma", &["tahoma.ttf"]),
    ("arial", &["arial.ttf"]),
];

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "noto-jp".to_string(),
        egui::FontData::from_static(include_bytes!("../assets/NotoSansJP-subset.otf")).into(),
    );
    // Windowsシステムフォントをフォールバックに
    let mut names = vec!["noto-jp".to_string()];
    // 同梱フォント（日本語中心）に無い文字はWindows標準フォントで補う
    // （韓国語・簡体/繁体中国語・タイ語・デーヴァナーガリー・アラビア文字等）
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    for (name, candidates) in FALLBACK_FONTS {
        for file in *candidates {
            let path = PathBuf::from(&windir).join("Fonts").join(file);
            if let Ok(data) = std::fs::read(&path) {
                if !data.is_empty() {
                    fonts
                        .font_data
                        .insert(name.to_string(), egui::FontData::from_owned(data).into());
                    names.push(name.to_string());
                    break;
                }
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
    // --lang <system|code> で表示言語を指定（未指定は日本語＝従来挙動）
    if let Some(pos) = args.iter().position(|a| a == "--lang") {
        if let Some(code) = args.get(pos + 1) {
            i18n::set_current(i18n::resolve_choice(code));
        }
    }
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
        println!("{}", crate::i18n::tf("k0001", &[format!("{}", VERSION)]));
        return 0;
    }
    let ffmpeg_dir = get_opt("--ffmpeg-dir").map(PathBuf::from);
    let engine = match Engine::detect(ffmpeg_dir.as_deref()) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("{}", crate::i18n::tf("k0002", &[format!("{}", e)]));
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
        eprintln!("{}", crate::i18n::tf("k0003", &[format!("{}", results.iter().filter(|r| r.ok).count()), format!("{}", results.len())]));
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
            eprintln!("{}", crate::i18n::tf("k0004", &[]));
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
    eprintln!("{}", crate::i18n::tf("k0005", &[]));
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
                item.status = crate::i18n::t("k0035").into();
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
    /// 言語選択（"system" または言語コード）。exe隣設定ファイルへ保存
    language_choice: String,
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
            language_choice: {
                let choice =
                    i18n::load_language_setting().unwrap_or_else(|| "system".to_string());
                i18n::set_current(i18n::resolve_choice(&choice));
                choice
            },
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
            self.log = crate::i18n::t("k0036").into();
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
                status: crate::i18n::t("k0035").into(),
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
            self.log = crate::i18n::t("k0036").into();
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
                    status: crate::i18n::t("k0035").into(),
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
                    status: crate::i18n::t("k0037").into(),
                    progress: 0.0,
                    report: None,
                    output: None,
                    skip_reason: Some(s.reason),
                });
            }
        }
        tab.reanalyze(&engine);
        self.log = crate::i18n::tf("k0006", &[format!("{}", added), format!("{}", skipped)]);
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
                    item.status = crate::i18n::t("k0038").into();
                    continue;
                }
                if a.blocked.is_some() {
                    item.status = crate::i18n::t("k0039").into();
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
                    item.status = crate::i18n::t("k0035").into();
                    item.progress = 0.0;
                    item.report = None;
                    jobs.push((idx, item.path.clone(), out));
                }
                Ok(None) => {
                    item.status = crate::i18n::t("k0040").into();
                }
                Err(e) => {
                    item.status = crate::i18n::tf("k0002", &[format!("{}", e)]);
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
            self.log = crate::i18n::t("k0041").into();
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
                    lines.push(crate::i18n::tf("k0007", &[format!("{}", root.display()), format!("{}", dup.display()), format!("{}", records.len()), format!("{}", ok), format!("{}", if ng > 0 {
                            crate::i18n::tf("k0428", &[format!("{}", ng)])
                        } else {
                            String::new()
                        })]));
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
                            None => crate::i18n::tf("k0008", &[format!("{}", report.result)]),
                            Some(e) => crate::i18n::tf("k0009", &[format!("{}", e)]),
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
            self.log = crate::i18n::t("k0042").into();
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
                    egui::RichText::new(crate::i18n::tf("k0010", &[format!("{}", VERSION)]))
                        .size(12.0)
                        .color(C_MUTED),
                );
                ui.add_space(10.0);
                // Language（全言語で英語表記。System Language が先頭）
                ui.label(
                    egui::RichText::new(crate::i18n::t("k0442"))
                        .size(12.0)
                        .strong()
                        .color(C_MUTED),
                );
                ui.add_space(4.0);
                let current_label = if self.language_choice == "system" {
                    crate::i18n::t("k0443").to_string()
                } else {
                    i18n::Lang::from_code(&self.language_choice)
                        .map(|l| l.native_name().to_string())
                        .unwrap_or_else(|| crate::i18n::t("k0443").to_string())
                };
                let mut new_choice: Option<String> = None;
                egui::ComboBox::from_id_salt("language_selector")
                    .selected_text(current_label)
                    .width(ui.available_width())
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                self.language_choice == "system",
                                crate::i18n::t("k0443"),
                            )
                            .clicked()
                        {
                            new_choice = Some("system".to_string());
                        }
                        for lang in i18n::LANGS {
                            if ui
                                .selectable_label(
                                    self.language_choice == lang.code(),
                                    lang.native_name(),
                                )
                                .clicked()
                            {
                                new_choice = Some(lang.code().to_string());
                            }
                        }
                    });
                if let Some(choice) = new_choice {
                    if choice != self.language_choice {
                        self.language_choice = choice.clone();
                        i18n::set_current(i18n::resolve_choice(&choice));
                        i18n::save_language_setting(&choice);
                        // 分析メッセージも新言語で作り直す
                        if let Some(engine) = self.engine.clone() {
                            self.image.reanalyze(&engine);
                            self.video.reanalyze(&engine);
                        }
                    }
                }
                ui.add_space(14.0);
                ui.label(
                    egui::RichText::new(crate::i18n::t("k0043"))
                        .size(12.0)
                        .strong()
                        .color(C_MUTED),
                );
                ui.add_space(4.0);
                for (kind, label, count) in [
                    (MediaKind::Image, crate::i18n::t("k0044"), self.image.items.len()),
                    (MediaKind::Video, crate::i18n::t("k0045"), self.video.items.len()),
                ] {
                    let selected = self.tab == kind;
                    let fill = if selected {
                        C_BLUE.linear_multiply(0.32)
                    } else {
                        C_CARD
                    };
                    let text = egui::RichText::new(crate::i18n::tf("k0011", &[format!("{}", label), format!("{}", count)]))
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
                    egui::RichText::new(crate::i18n::t("k0046"))
                        .size(11.5)
                        .color(C_MUTED),
                );

                ui.add_space(18.0);
                ui.separator();
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(crate::i18n::t("k0047"))
                        .size(12.0)
                        .strong()
                        .color(C_MUTED),
                );
                ui.add_space(4.0);
                match &self.engine {
                    Some(e) => {
                        ui.horizontal(|ui| {
                            badge(ui, crate::i18n::t("k0048"), C_GREEN);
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
                        badge(ui, crate::i18n::t("k0049"), C_RED);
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
                            badge(ui, crate::i18n::t("k0050"), C_GREEN);
                        });
                        if let Some(v) = &e.jxl_version {
                            ui.label(egui::RichText::new(v).size(11.5).color(C_MUTED));
                        }
                        ui.label(
                            egui::RichText::new(crate::i18n::t("k0051"))
                                .size(11.5)
                                .color(C_MUTED),
                        );
                    }
                    Some(_) => {
                        badge(ui, crate::i18n::t("k0052"), C_ORANGE);
                        ui.label(
                            egui::RichText::new(
                                crate::i18n::t("k0053"),
                            )
                            .size(11.5)
                            .color(C_MUTED),
                        );
                    }
                    None => {}
                }
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(crate::i18n::t("k0054"))
                        .size(12.0)
                        .color(C_MUTED),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.ffmpeg_dir_text)
                        .desired_width(ui.available_width()),
                );
                if ui
                    .add(
                        egui::Button::new(crate::i18n::t("k0055"))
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
                            self.log = crate::i18n::tf("k0012", &[format!("{}", e.version)]);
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
                        crate::i18n::t("k0056"),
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
                        egui::RichText::new(crate::i18n::t("k0057"))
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
                                    crate::i18n::t("k0058")
                                } else {
                                    crate::i18n::t("k0059")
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
                            egui::Button::new(crate::i18n::t("k0060"))
                                .min_size(egui::vec2(0.0, 42.0)),
                        )
                        .clicked()
                    {
                        self.cancel.store(true, Ordering::SeqCst);
                        self.log =
                            crate::i18n::t("k0061").into();
                    }
                    if ui
                        .add_enabled(
                            can_start,
                            egui::Button::new(crate::i18n::t("k0062"))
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
                                item.status = crate::i18n::t("k0035").into();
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
                            egui::Button::new(crate::i18n::t("k0063"))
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
                            self.log = crate::i18n::t("k0064").into();
                        } else if let Some(path) = rfd::FileDialog::new()
                            .set_file_name("media-converter-report.json")
                            .save_file()
                        {
                            match serde_json::to_string_pretty(&reports) {
                                Ok(json) => match std::fs::write(&path, json) {
                                    Ok(_) => {
                                        self.log =
                                            crate::i18n::tf("k0013", &[format!("{}", path.display())])
                                    }
                                    Err(e) => {
                                        self.log = crate::i18n::tf("k0014", &[format!("{}", e)])
                                    }
                                },
                                Err(e) => {
                                    self.log = crate::i18n::tf("k0015", &[format!("{}", e)])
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
                        MediaKind::Image => crate::i18n::t("k0044"),
                        MediaKind::Video => crate::i18n::t("k0045"),
                    });
                });
                ui.label(
                    egui::RichText::new(match kind {
                        MediaKind::Image => {
                            crate::i18n::t("k0065")
                        }
                        MediaKind::Video => {
                            crate::i18n::t("k0066")
                        }
                    })
                    .color(C_MUTED),
                );
                ui.add_space(10.0);

                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // ① 入力
                        card(ui, crate::i18n::t("k0067"), C_BLUE, |ui| {
                            let tab = self.current();
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(
                                        !running,
                                        egui::Button::new(crate::i18n::t("k0068"))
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
                                                    status: crate::i18n::t("k0035").into(),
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
                                        egui::Button::new(crate::i18n::t("k0069"))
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
                                                    crate::i18n::t("k0035").into()
                                                } else {
                                                    crate::i18n::t("k0037").into()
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
                                        egui::Button::new(crate::i18n::t("k0070"))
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
                                    crate::i18n::t("k0071"),
                                );
                                // 依存関係: 構造再現は常時オンオフ可能で、
                                // OFFにすると対象外も自動OFF。対象外をONに
                                // すると構造再現も自動ON。どちらも
                                // グレーアウトしない。
                                let mut preserve = tab.settings.preserve_structure;
                                if ui
                                    .checkbox(&mut preserve, crate::i18n::t("k0072"))
                                    .changed()
                                {
                                    tab.settings.set_preserve_structure(preserve);
                                }
                                let mut copy_non = tab.settings.copy_non_targets;
                                if ui
                                    .checkbox(&mut copy_non, crate::i18n::t("k0073"))
                                    .changed()
                                {
                                    tab.settings.set_copy_non_targets(copy_non);
                                }
                            });
                            if tab.settings.copy_non_targets {
                                ui.label(
                                    egui::RichText::new(
                                        crate::i18n::t("k0074"),
                                    )
                                    .size(12.0)
                                    .color(C_MUTED),
                                );
                            }
                            ui.label(
                                egui::RichText::new(
                                    crate::i18n::t("k0075"),
                                )
                                .size(12.0)
                                .color(C_MUTED),
                            );
                        });
                        ui.add_space(12.0);

                        // ② 出力設定
                        card(ui, crate::i18n::t("k0076"), C_BLUE, |ui| {
                            let tab = self.current();
                            ui.horizontal(|ui| {
                                ui.label(crate::i18n::t("k0077"));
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
                                    ui.label(crate::i18n::t("k0078"));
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
                                            crate::i18n::t("k0079"),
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
                                    ui.label(crate::i18n::t("k0080"));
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
                                        crate::i18n::t("k0081"),
                                    )
                                    .size(12.0)
                                    .color(C_MUTED),
                                );
                            }
                            ui.horizontal(|ui| {
                                ui.label(crate::i18n::t("k0082"));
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
                                            crate::i18n::t("k0083")
                                        }
                                        MediaKind::Video => {
                                            crate::i18n::t("k0084")
                                        }
                                    })
                                    .size(12.0)
                                    .color(C_MUTED),
                                );
                            }
                            ui.horizontal(|ui| {
                                ui.label(crate::i18n::t("k0085"));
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
                                        egui::Button::new(crate::i18n::t("k0086")),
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
                                if ui.button(crate::i18n::t("k0087")).clicked() {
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
                                ui.label(crate::i18n::t("k0088"));
                                ui.radio_value(
                                    &mut tab.settings.collision,
                                    Collision::Rename,
                                    crate::i18n::t("k0089"),
                                );
                                ui.radio_value(
                                    &mut tab.settings.collision,
                                    Collision::Skip,
                                    crate::i18n::t("k0037"),
                                );
                                ui.radio_value(
                                    &mut tab.settings.collision,
                                    Collision::Overwrite,
                                    crate::i18n::t("k0090"),
                                );
                                ui.separator();
                                ui.label(crate::i18n::t("k0091"));
                                ui.add(egui::Slider::new(
                                    &mut tab.settings.parallel,
                                    1..=8,
                                ));
                            });
                        });
                        ui.add_space(12.0);

                        // ③ 品質の詳細設定
                        card(ui, crate::i18n::t("k0092"), C_BLUE, |ui| {
                            let tab = self.current();
                            if kind == MediaKind::Image {
                                ui.horizontal(|ui| {
                                    ui.label(crate::i18n::t("k0093"));
                                    ui.add(egui::Slider::new(
                                        &mut tab.settings.jpg_quality,
                                        50..=100,
                                    ));
                                    ui.checkbox(
                                        &mut tab.settings.bg_white,
                                        crate::i18n::t("k0094"),
                                    );
                                    if ui.button(crate::i18n::t("k0095")).clicked() {
                                        settings_changed = true;
                                    }
                                });
                                ui.label(
                                    egui::RichText::new(
                                        crate::i18n::t("k0096"),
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
                                        crate::i18n::t("k0097"),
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
                        card(ui, crate::i18n::t("k0098"), C_BLUE, |ui| {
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
                                badge(ui, &crate::i18n::tf("k0016", &[format!("{}", total)]), C_GRAY_BADGE);
                                badge(ui, &crate::i18n::tf("k0017", &[format!("{}", done)]), C_GREEN);
                                if warn > 0 {
                                    badge(
                                        ui,
                                        &crate::i18n::tf("k0018", &[format!("{}", warn)]),
                                        C_ORANGE,
                                    );
                                }
                                if failed > 0 {
                                    badge(ui, &crate::i18n::tf("k0019", &[format!("{}", failed)]), C_RED);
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
                                        crate::i18n::t("k0099"),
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
                                                            &crate::i18n::tf("k0020", &[format!("{}", reason)]),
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
                                                                &crate::i18n::tf("k0021", &[format!("{}", u)]),
                                                                C_RED,
                                                            );
                                                        } else if let Some(b) =
                                                            &a.blocked
                                                        {
                                                            badge(
                                                                ui,
                                                                &crate::i18n::tf("k0022", &[format!("{}", b)]),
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
                                                                crate::i18n::tf("k0023", &[format!("{}", planned
                                                                        .display())]),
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
                                                            crate::i18n::tf("k0024", &[format!("{}", name)]),
                                                            |ui| {
                                                                ui.label(crate::i18n::tf("k0025", &[format!("{}", a.method)]));
                                                                for d in &a.dims {
                                                                    ui.label(crate::i18n::tf("k0026", &[format!("{}", d.name), format!("{}", d.before), format!("{}", d.after), format!("{}", d.status)]));
                                                                }
                                                                if let Some(r) =
                                                                    &item.report
                                                                {
                                                                    ui.separator();
                                                                    ui.label(crate::i18n::tf("k0027", &[format!("{}", r.result)]));
                                                                    if !r.size_comparison
                                                                        .is_empty()
                                                                    {
                                                                        ui.label(crate::i18n::tf("k0028", &[format!("{}", r.size_comparison)]));
                                                                    }
                                                                    if let Some(pm) =
                                                                        r.pixel_match
                                                                    {
                                                                        ui.label(crate::i18n::tf("k0029", &[format!("{}", if pm {
                                                                                crate::i18n::t("k0347")
                                                                            } else {
                                                                                crate::i18n::t("k0348")
                                                                            })]));
                                                                    }
                                                                    if let Some(or) =
                                                                        r.original_restored
                                                                    {
                                                                        ui.label(crate::i18n::tf("k0030", &[format!("{}", if or {
                                                                                crate::i18n::t("k0429")
                                                                            } else {
                                                                                crate::i18n::t("k0348")
                                                                            })]));
                                                                    }
                                                                    if !r
                                                                        .verification_details
                                                                        .is_empty()
                                                                    {
                                                                        ui.label(
                                                                            crate::i18n::t("k0100"),
                                                                        );
                                                                        for d in &r
                                                                            .verification_details
                                                                        {
                                                                            ui.label(
                                                                                crate::i18n::tf("k0026", &[format!("{}", d.item), format!("{}", d.input), format!("{}", d.output), format!("{}", d.verdict)]),
                                                                            );
                                                                        }
                                                                    }
                                                                    if !r.kept.is_empty()
                                                                    {
                                                                        ui.label(crate::i18n::tf("k0031", &[format!("{}", r.kept.join(
                                                                                " / ",
                                                                            ))]));
                                                                    }
                                                                    if !r.lost.is_empty()
                                                                    {
                                                                        ui.label(crate::i18n::tf("k0032", &[format!("{}", r.lost.join(
                                                                                " / ",
                                                                            ))]));
                                                                    }
                                                                    if !r
                                                                        .unverified
                                                                        .is_empty()
                                                                    {
                                                                        ui.label(crate::i18n::tf("k0033", &[format!("{}", r.unverified
                                                                                .join(
                                                                                    " / ",
                                                                                ))]));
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
            egui::Window::new(crate::i18n::t("k0101"))
                .open(&mut open)
                .collapsible(false)
                .resizable(true)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        badge(ui, crate::i18n::t("k0102"), C_ORANGE);
                        ui.label(
                            crate::i18n::t("k0103"),
                        );
                    });
                    ui.add_space(6.0);
                    for (_, count, desc) in &groups {
                        ui.label(crate::i18n::tf("k0034", &[format!("{}", desc), format!("{}", count)]));
                    }
                    ui.checkbox(&mut self.permission_detail, crate::i18n::t("k0104"));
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
                                    egui::RichText::new(crate::i18n::t("k0105"))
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
                                egui::Button::new(crate::i18n::t("k0106"))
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
                self.log = crate::i18n::t("k0107").into();
            }
        }
    }
}

#[cfg(test)]
mod font_tests {
    use super::FALLBACK_FONTS;

    #[test]
    fn devanagari_fallback_includes_ttc_filename() {
        // 実機の Nirmala UI は Nirmala.ttc（v0.5.0 の豆腐原因）
        let nirmala = FALLBACK_FONTS.iter().find(|(n, _)| *n == "nirmala").unwrap();
        assert!(nirmala.1.contains(&"Nirmala.ttc"));
        // 全フォントに候補があり、重複名がない
        let mut names: Vec<&str> = FALLBACK_FONTS.iter().map(|(n, _)| *n).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), FALLBACK_FONTS.len());
        assert!(FALLBACK_FONTS.iter().all(|(_, c)| !c.is_empty()));
    }
}
