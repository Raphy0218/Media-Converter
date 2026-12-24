//! Media Converter コア: 解析・損失判定・変換・検証。
//! 理念: 品質保護最優先。損失・非可逆・判定不能は明示許可なしに実行しない。
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub const VERSION: &str = "0.5.1";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum MediaKind {
    Image,
    Video,
}
impl MediaKind {
    pub fn label(&self) -> &'static str {
        match self {
            MediaKind::Image => crate::i18n::t("k0182"),
            MediaKind::Video => crate::i18n::t("k0183"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum VideoCodecChoice {
    Auto,
    H264,
    H264Lossless,
    H265,
    H265Lossless,
    Av1,
    Av1Lossless,
}
impl VideoCodecChoice {
    pub fn label(&self) -> &'static str {
        match self {
            VideoCodecChoice::Auto => crate::i18n::t("k0184"),
            VideoCodecChoice::H264 => "H.264",
            VideoCodecChoice::H264Lossless => crate::i18n::t("k0185"),
            VideoCodecChoice::H265 => "H.265",
            VideoCodecChoice::H265Lossless => crate::i18n::t("k0186"),
            VideoCodecChoice::Av1 => "AV1",
            VideoCodecChoice::Av1Lossless => crate::i18n::t("k0187"),
        }
    }
    /// 複製フォルダ名に付けるコーデック名（自動はNone＝付けない）
    pub fn folder_label(&self) -> Option<&'static str> {
        match self {
            VideoCodecChoice::Auto => None,
            VideoCodecChoice::H264 => Some("H.264"),
            VideoCodecChoice::H264Lossless => Some("H.264 Lossless"),
            VideoCodecChoice::H265 => Some("H.265"),
            VideoCodecChoice::H265Lossless => Some("H.265 Lossless"),
            VideoCodecChoice::Av1 => Some("AV1"),
            VideoCodecChoice::Av1Lossless => Some("AV1 Lossless"),
        }
    }
    pub fn is_lossless(&self) -> bool {
        matches!(
            self,
            VideoCodecChoice::H264Lossless
                | VideoCodecChoice::H265Lossless
                | VideoCodecChoice::Av1Lossless
        )
    }
    pub fn codec_name(&self) -> Option<&'static str> {
        match self {
            VideoCodecChoice::Auto => None,
            VideoCodecChoice::H264 | VideoCodecChoice::H264Lossless => Some("h264"),
            VideoCodecChoice::H265 | VideoCodecChoice::H265Lossless => Some("hevc"),
            VideoCodecChoice::Av1 | VideoCodecChoice::Av1Lossless => Some("av1"),
        }
    }
}

/// JPEG XL出力時の変換方式。JPEG入力ではRecompressionを最優先する。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
pub enum JxlMethod {
    /// 自動（JPEG入力はJPEG Recompression優先、不可なら勝手に落とさず方式選択を要求）
    #[default]
    Auto,
    /// JPEG Recompression（可逆トランスコード、cjxl必須）
    JpegRecompression,
    /// 通常JXL Lossless（デコード→再エンコード）
    Lossless,
}
impl JxlMethod {
    pub fn label(&self) -> &'static str {
        match self {
            JxlMethod::Auto => crate::i18n::t("k0188"),
            JxlMethod::JpegRecompression => crate::i18n::t("k0189"),
            JxlMethod::Lossless => crate::i18n::t("k0190"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Collision {
    Skip,
    Rename,
    Overwrite,
}

/// 出力先モード
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
pub enum OutputMode {
    /// 出力先フォルダを指定する（従来の既定）
    #[default]
    Specified,
    /// 元ファイルと同じフォルダに出力する
    SameFolder,
    /// 元のフォルダを複製して出力する（隣に「{元フォルダ名} {拡張子}」等を作る）
    DuplicateFolder,
}
impl OutputMode {
    pub fn label(&self) -> &'static str {
        match self {
            OutputMode::Specified => crate::i18n::t("k0191"),
            OutputMode::SameFolder => crate::i18n::t("k0192"),
            OutputMode::DuplicateFolder => crate::i18n::t("k0193"),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    pub out_format: String,
    pub video_codec: VideoCodecChoice,
    pub jpg_quality: u8,
    pub crf_h264: u8,
    pub crf_h265: u8,
    pub crf_av1: u8,
    pub bg_white: bool,
    pub collision: Collision,
    pub parallel: usize,
    pub recursive: bool,
    pub preserve_structure: bool,
    pub output_dir: Option<PathBuf>,
    pub same_folder: bool,
    pub ffmpeg_dir: Option<PathBuf>,
    #[serde(default)]
    pub jxl_method: JxlMethod,
    #[serde(default)]
    pub output_mode: OutputMode,
    /// 複製モード時、変換対象外ファイルも構造ごとそのままコピーして再現する
    #[serde(default)]
    pub copy_non_targets: bool,
}
impl Settings {
    pub fn default_for(kind: MediaKind) -> Self {
        Settings {
            out_format: match kind {
                MediaKind::Image => "png".into(),
                MediaKind::Video => "mp4".into(),
            },
            video_codec: VideoCodecChoice::Auto,
            jpg_quality: 95,
            crf_h264: 18,
            crf_h265: 20,
            crf_av1: 28,
            bg_white: true,
            collision: Collision::Rename,
            parallel: 2,
            recursive: true,
            preserve_structure: true,
            output_dir: None,
            same_folder: false,
            ffmpeg_dir: None,
            jxl_method: JxlMethod::Auto,
            output_mode: OutputMode::Specified,
            copy_non_targets: false,
        }
    }

    /// 「フォルダ構造を再現」の切替。OFFにすると
    /// 「変換対象外も完璧に再現」も自動的にOFFになる。
    /// ONは単体で可能（対象外チェックは変えない）。
    pub fn set_preserve_structure(&mut self, on: bool) {
        self.preserve_structure = on;
        if !on {
            self.copy_non_targets = false;
        }
    }

    /// 「変換対象外も完璧に再現」の切替。ONにすると
    /// 「フォルダ構造を再現」も自動的にONになる。
    /// OFFは単体で可能（構造再現はそのまま）。
    pub fn set_copy_non_targets(&mut self, on: bool) {
        self.copy_non_targets = on;
        if on {
            self.preserve_structure = true;
        }
    }
}

pub const IMAGE_OUT_FORMATS: &[&str] = &["png", "jpg", "webp", "gif", "bmp", "tiff", "avif", "jxl"];
pub const VIDEO_OUT_FORMATS: &[&str] = &["mp4", "mkv", "webm", "mov"];
const IMAGE_IN_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff", "avif", "jxl", "apng",
];
const VIDEO_IN_EXTS: &[&str] = &["mp4", "mkv", "webm", "mov", "m4v", "avi", "ts", "m2ts", "mpg", "mpeg", "wmv", "flv", "3gp"];
/// 別カテゴリ（通常変換では非対応と明示する）
const SEPARATE_CATEGORY_EXTS: &[(&str, &str)] = &[
    ("svg", "SVGはベクター画像で、ラスター化には出力解像度の指定が必要なため別カテゴリ（未対応）"),
    ("psd", "PSDはレイヤー構造を持つため別カテゴリ（未対応）"),
    ("psb", "PSBはレイヤー構造を持つため別カテゴリ（未対応）"),
    ("exr", "EXRはHDR/浮動小数点画像のため別カテゴリ（未対応）"),
    ("hdr", "HDR画像はトーンマッピング判断が必要なため別カテゴリ（未対応）"),
    ("dng", "RAWは現像処理が必要なため別カテゴリ（未対応）"),
    ("cr2", "RAWは現像処理が必要なため別カテゴリ（未対応）"),
    ("cr3", "RAWは現像処理が必要なため別カテゴリ（未対応）"),
    ("nef", "RAWは現像処理が必要なため別カテゴリ（未対応）"),
    ("nrw", "RAWは現像処理が必要なため別カテゴリ（未対応）"),
    ("arw", "RAWは現像処理が必要なため別カテゴリ（未対応）"),
    ("raf", "RAWは現像処理が必要なため別カテゴリ（未対応）"),
    ("orf", "RAWは現像処理が必要なため別カテゴリ（未対応）"),
    ("rw2", "RAWは現像処理が必要なため別カテゴリ（未対応）"),
    ("pef", "RAWは現像処理が必要なため別カテゴリ（未対応）"),
    ("heic", "HEICはライセンス確認が済んでいないため未対応"),
    ("heif", "HEIFはライセンス確認が済んでいないため未対応"),
];

pub fn ext_lower(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}
pub fn separate_category_reason(ext: &str) -> Option<&'static str> {
    // 理由文は表示言語で返す（const表の日本語は原文保持用）
    let key = match ext {
        "svg" => "k0434",
        "psd" => "k0435",
        "psb" => "k0436",
        "exr" => "k0437",
        "hdr" => "k0438",
        "dng" | "cr2" | "cr3" | "nef" | "nrw" | "arw" | "raf" | "orf" | "rw2" | "pef" => "k0439",
        "heic" => "k0440",
        "heif" => "k0441",
        _ => return None,
    };
    Some(crate::i18n::t(key))
}
pub fn is_supported_input_ext(kind: MediaKind, ext: &str) -> bool {
    match kind {
        MediaKind::Image => IMAGE_IN_EXTS.contains(&ext),
        MediaKind::Video => VIDEO_IN_EXTS.contains(&ext),
    }
}
pub fn is_known_media_ext(ext: &str) -> bool {
    IMAGE_IN_EXTS.contains(&ext)
        || VIDEO_IN_EXTS.contains(&ext)
        || separate_category_reason(ext).is_some()
        || ["mp3", "aac", "flac", "opus", "wav", "m4a", "ogg", "ico", "tga", "jp2"].contains(&ext)
}

// ---------- エンジン ----------
#[derive(Clone, Debug)]
pub struct Engine {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    pub version: String,
    pub encoders: HashSet<String>,
    /// libjxl公式ツール（JPEG Recompression等に使用）。検出順: exe隣tools → exe隣 → ffmpegフォルダ → PATH
    pub cjxl: Option<PathBuf>,
    pub djxl: Option<PathBuf>,
    pub jxlinfo: Option<PathBuf>,
    pub jxl_version: Option<String>,
}

fn tool_candidates(extra_dir: Option<&Path>, ffmpeg: Option<&Path>) -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(p) = exe.parent() {
            candidates.push(p.join("tools"));
            candidates.push(p.to_path_buf());
        }
    }
    if let Some(d) = extra_dir {
        candidates.push(d.to_path_buf());
        candidates.push(d.join("bin"));
        candidates.push(d.join("tools"));
    }
    if let Some(ff) = ffmpeg {
        if let Some(p) = ff.parent() {
            candidates.push(p.to_path_buf());
            candidates.push(p.join("tools"));
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for p in std::env::split_paths(&path_var) {
            candidates.push(p);
        }
    }
    candidates
}

fn find_tool(name: &str, candidates: &[PathBuf]) -> Option<PathBuf> {
    let exe_name = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    candidates
        .iter()
        .map(|d| d.join(&exe_name))
        .find(|p| p.is_file())
}
impl Engine {
    #[allow(dead_code)]
    pub fn has_encoder(&self, name: &str) -> bool {
        self.encoders.contains(name)
    }
    pub fn detect(dir: Option<&Path>) -> Result<Engine, String> {
        let exe_name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
        let probe_name = if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" };
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(d) = dir {
            candidates.push(d.to_path_buf());
            candidates.push(d.join("bin"));
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(p) = exe.parent() {
                candidates.push(p.to_path_buf());
                candidates.push(p.join("ffmpeg").join("bin"));
            }
        }
        if cfg!(windows) {
            candidates.push(PathBuf::from(r"C:\ffmpeg\bin"));
            candidates.push(PathBuf::from(r"C:\ffmpeg"));
        }
        if let Some(path_var) = std::env::var_os("PATH") {
            for p in std::env::split_paths(&path_var) {
                candidates.push(p);
            }
        }
        for cand in candidates {
            let ff = cand.join(exe_name);
            let fp = cand.join(probe_name);
            if ff.is_file() && fp.is_file() {
                return Self::from_paths_with_dir(ff, fp, dir);
            }
        }
        Err(crate::i18n::t("k0194").into())
    }
    pub fn from_paths(ffmpeg: PathBuf, ffprobe: PathBuf) -> Result<Engine, String> {
        Self::from_paths_with_dir(ffmpeg, ffprobe, None)
    }
    pub fn from_paths_with_dir(
        ffmpeg: PathBuf,
        ffprobe: PathBuf,
        extra_dir: Option<&Path>,
    ) -> Result<Engine, String> {
        let out = run_capture(&ffmpeg, &["-hide_banner", "-version"])?;
        let version = out.lines().next().unwrap_or("unknown").trim().to_string();
        let enc = run_capture(&ffmpeg, &["-hide_banner", "-encoders"]).unwrap_or_default();
        let mut encoders = HashSet::new();
        for line in enc.lines() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 2 && parts[0].len() == 6 {
                encoders.insert(parts[1].to_string());
            }
        }
        let candidates = tool_candidates(extra_dir, Some(&ffmpeg));
        let cjxl = find_tool("cjxl", &candidates);
        let djxl = find_tool("djxl", &candidates);
        let jxlinfo = find_tool("jxlinfo", &candidates);
        let jxl_version = cjxl.as_ref().and_then(|c| {
            run_capture_combined(c, &["--version"])
                .ok()
                .and_then(|o| o.lines().next().map(|l| l.trim().to_string()))
        });
        Ok(Engine {
            ffmpeg,
            ffprobe,
            version,
            encoders,
            cjxl,
            djxl,
            jxlinfo,
            jxl_version,
        })
    }
}

fn base_command(prog: &Path) -> Command {
    let mut c = Command::new(prog);
    c.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}
pub fn run_capture(prog: &Path, args: &[&str]) -> Result<String, String> {
    let out = base_command(prog)
        .args(args)
        .output()
        .map_err(|e| crate::i18n::tf("k0108", &[format!("{}", prog.display()), format!("{}", e)]))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        Err(crate::i18n::tf("k0109", &[format!("{}", prog.display()), format!("{}", String::from_utf8_lossy(&out.stderr).trim())]))
    }
}

pub fn run_capture_combined(prog: &Path, args: &[&str]) -> Result<String, String> {
    let out = base_command(prog)
        .args(args)
        .output()
        .map_err(|e| crate::i18n::tf("k0108", &[format!("{}", prog.display()), format!("{}", e)]))?;
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    if out.status.success() {
        Ok(text)
    } else {
        Err(crate::i18n::tf("k0109", &[format!("{}", prog.display()), format!("{}", text.trim())]))
    }
}

// ---------- プローブ ----------
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StreamInfo {
    pub index: usize,
    pub codec_type: String,
    pub codec_name: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub pix_fmt: Option<String>,
    pub avg_frame_rate: Option<String>,
    pub duration: Option<f64>,
    pub nb_frames: Option<u64>,
    pub channels: Option<u32>,
    pub sample_rate: Option<u32>,
    pub color_space: Option<String>,
    pub color_transfer: Option<String>,
    pub color_primaries: Option<String>,
    #[serde(default)]
    pub color_range: Option<String>,
    pub bits_per_raw_sample: Option<u32>,
}
impl StreamInfo {
    pub fn fps(&self) -> Option<f64> {
        let s = self.avg_frame_rate.as_ref()?;
        let (a, b) = s.split_once('/')?;
        let a: f64 = a.parse().ok()?;
        let b: f64 = b.parse().ok()?;
        if b == 0.0 {
            None
        } else {
            Some(a / b)
        }
    }
    pub fn has_alpha(&self) -> bool {
        let p = self.pix_fmt.clone().unwrap_or_default();
        p.contains("rgba")
            || p.contains("argb")
            || p.contains("bgra")
            || p.contains("abgr")
            || p.starts_with("yuva")
            || p.contains("ya16")
            || p.contains("ya8")
            || p == "pal8"
    }
    pub fn bit_depth(&self) -> u32 {
        if let Some(b) = self.bits_per_raw_sample {
            if b > 0 {
                return b;
            }
        }
        let p = self.pix_fmt.clone().unwrap_or_default();
        for (pat, d) in [
            ("16", 16u32),
            ("14", 14),
            ("12", 12),
            ("10", 10),
            ("9", 9),
        ] {
            if p.contains(pat) {
                return d;
            }
        }
        if p.contains("48") || p.contains("64") {
            return 16;
        }
        8
    }
    pub fn is_hdr(&self) -> bool {
        matches!(
            self.color_transfer.as_deref(),
            Some("smpte2084") | Some("arib-std-b67")
        )
    }
    /// pix_fmtからクロマサブサンプリングを判定する（判定不能は「不明」）
    pub fn chroma_subsampling(&self) -> &'static str {
        chroma_subsampling_of(self.pix_fmt.as_deref().unwrap_or(""))
    }
}

/// pix_fmt名からクロマサブサンプリング表記を得る
pub fn chroma_subsampling_of(pix_fmt: &str) -> &'static str {
    let p = pix_fmt;
    if p.contains("444") {
        "4:4:4"
    } else if p.contains("422") {
        "4:2:2"
    } else if p.contains("420") {
        "4:2:0"
    } else if p.contains("440") {
        "4:4:0"
    } else if p.contains("411") || p.contains("410") {
        "4:1:1/4:1:0"
    } else if p.starts_with("gray") || p.starts_with("ya") {
        crate::i18n::t("k0195")
    } else if p.starts_with("rgb")
        || p.starts_with("bgr")
        || p.starts_with("argb")
        || p.starts_with("abgr")
        || p.starts_with("gbr")
        || p == "pal8"
    {
        crate::i18n::t("k0196")
    } else {
        crate::i18n::t("k0197")
    }
}

/// 音声コーデックの可逆性分類（ALAC変換の判定に使う）
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AudioClass {
    /// 可逆音声（PCM/FLAC/ALAC等）: ALAC化は可逆変換
    Lossless,
    /// 非可逆音声（AAC/MP3/Opus等）: ALAC化しても失われた情報は戻らない
    Lossy,
    /// 判定不能（DTSはコア非可逆/HD MA可逆が混在するため等）
    Unknown,
}
impl AudioClass {
    pub fn label(&self) -> &'static str {
        match self {
            AudioClass::Lossless => crate::i18n::t("k0198"),
            AudioClass::Lossy => crate::i18n::t("k0199"),
            AudioClass::Unknown => crate::i18n::t("k0200"),
        }
    }
}

/// 入力音声コーデック名から可逆性を分類する。
/// 可逆: pcm_* / flac / alac / tta / wavpack / ape / tak / mlp / truehd / als / shn
/// 非可逆: aac / mp3 / mp2 / opus / vorbis / ac3 / eac3 / wmav* / adpcm_* / amr_* / atrac* 等
/// 不明: dts（コアは非可逆、DTS-HD MAは可逆だがコーデック名だけでは判別不可）・その他
pub fn classify_audio_codec(codec: &str) -> AudioClass {
    let c = codec.to_lowercase();
    if c.starts_with("pcm_")
        || matches!(
            c.as_str(),
            "flac" | "alac" | "tta" | "wavpack" | "ape" | "tak" | "mlp" | "truehd" | "als"
                | "shn" | "wmalossless" | "dsd_lsbf" | "dsd_msbf" | "dsd_lsbf_planar" | "dsd_msbf_planar"
        )
    {
        AudioClass::Lossless
    } else if c.starts_with("adpcm_")
        || c.starts_with("amr_")
        || c.starts_with("atrac")
        || c.starts_with("wmav")
        || matches!(
            c.as_str(),
            "aac" | "mp3" | "mp2" | "mp1" | "opus" | "vorbis" | "ac3" | "eac3" | "speex"
                | "gsm" | "gsm_ms" | "qcelp" | "evrc" | "cook" | "sipr" | "ralf" | "nellymoser"
                | "musepack7" | "musepack8" | "wmapro"
        )
    {
        AudioClass::Lossy
    } else {
        AudioClass::Unknown
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Probe {
    pub streams: Vec<StreamInfo>,
    pub format_name: String,
    pub duration: Option<f64>,
    pub size: Option<u64>,
    pub chapters: usize,
}
impl Probe {
    pub fn video(&self) -> Option<&StreamInfo> {
        self.streams.iter().find(|s| s.codec_type == "video")
    }
    pub fn audios(&self) -> Vec<&StreamInfo> {
        self.streams
            .iter()
            .filter(|s| s.codec_type == "audio")
            .collect()
    }
    pub fn subtitles(&self) -> Vec<&StreamInfo> {
        self.streams
            .iter()
            .filter(|s| s.codec_type == "subtitle")
            .collect()
    }
    pub fn attachments(&self) -> Vec<&StreamInfo> {
        self.streams
            .iter()
            .filter(|s| s.codec_type == "attachment")
            .collect()
    }
}

pub fn probe(engine: &Engine, path: &Path, count_frames: bool) -> Result<Probe, String> {
    let mut args: Vec<String> = vec![
        "-v".into(),
        "error".into(),
        "-protocol_whitelist".into(),
        "file".into(),
    ];
    if count_frames {
        args.push("-count_frames".into());
    }
    args.extend([
        "-show_streams".into(),
        "-show_format".into(),
        "-show_chapters".into(),
        "-of".into(),
        "json".into(),
        path.to_string_lossy().to_string(),
    ]);
    let out = base_command(&engine.ffprobe)
        .args(&args)
        .output()
        .map_err(|e| crate::i18n::tf("k0110", &[format!("{}", e)]))?;
    if !out.status.success() {
        return Err(crate::i18n::tf("k0111", &[format!("{}", String::from_utf8_lossy(&out.stderr).trim())]));
    }
    let v: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| crate::i18n::tf("k0112", &[format!("{}", e)]))?;
    let mut p = Probe::default();
    if let Some(streams) = v.get("streams").and_then(|s| s.as_array()) {
        for s in streams {
            let get_s = |k: &str| s.get(k).and_then(|x| x.as_str()).map(|x| x.to_string());
            let get_u = |k: &str| {
                s.get(k).and_then(|x| {
                    x.as_u64()
                        .or_else(|| x.as_str().and_then(|t| t.parse().ok()))
                })
            };
            let get_f = |k: &str| {
                s.get(k).and_then(|x| {
                    x.as_f64()
                        .or_else(|| x.as_str().and_then(|t| t.parse().ok()))
                })
            };
            p.streams.push(StreamInfo {
                index: get_u("index").unwrap_or(0) as usize,
                codec_type: get_s("codec_type").unwrap_or_default(),
                codec_name: get_s("codec_name").unwrap_or_default(),
                width: get_u("width").map(|x| x as u32),
                height: get_u("height").map(|x| x as u32),
                pix_fmt: get_s("pix_fmt"),
                avg_frame_rate: get_s("avg_frame_rate"),
                duration: get_f("duration"),
                nb_frames: get_u("nb_read_frames").or_else(|| get_u("nb_frames")),
                channels: get_u("channels").map(|x| x as u32),
                sample_rate: get_u("sample_rate").map(|x| x as u32),
                color_space: get_s("color_space"),
                color_transfer: get_s("color_transfer"),
                color_primaries: get_s("color_primaries"),
                color_range: get_s("color_range"),
                bits_per_raw_sample: get_u("bits_per_raw_sample").map(|x| x as u32),
            });
        }
    }
    if let Some(f) = v.get("format") {
        p.format_name = f
            .get("format_name")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        p.duration = f
            .get("duration")
            .and_then(|x| x.as_str())
            .and_then(|x| x.parse().ok());
        p.size = f
            .get("size")
            .and_then(|x| x.as_str())
            .and_then(|x| x.parse().ok());
    }
    p.chapters = v
        .get("chapters")
        .and_then(|c| c.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    if p.streams.is_empty() {
        return Err(crate::i18n::t("k0201").into());
    }
    // ffprobeがアニメーションWebP/APNGのフレーム数を返せない場合のフォールバック
    if count_frames {
        if let Some(n) = count_animation_chunks(path) {
            if n > 1 {
                if let Some(v) = p.streams.iter_mut().find(|s| s.codec_type == "video") {
                    if v.nb_frames.unwrap_or(0) < n {
                        v.nb_frames = Some(n);
                    }
                }
            }
        }
    }
    Ok(p)
}

/// WebP(ANMF) / APNG(fcTL) のチャンク数を数える（ffprobeで数えられない環境向け）
pub fn count_animation_chunks(path: &Path) -> Option<u64> {
    let data = std::fs::read(path).ok()?;
    count_animation_chunks_bytes(&data)
}
pub fn count_animation_chunks_bytes(data: &[u8]) -> Option<u64> {
    if data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        let mut count = 0u64;
        let mut pos = 12usize;
        while pos + 8 <= data.len() {
            let tag = &data[pos..pos + 4];
            let size = u32::from_le_bytes(data[pos + 4..pos + 8].try_into().ok()?) as usize;
            if tag == b"ANMF" {
                count += 1;
            }
            pos += 8 + size + (size % 2);
        }
        return Some(count);
    }
    if data.len() >= 8 && &data[0..8] == b"\x89PNG\r\n\x1a\n" {
        let mut count = 0u64;
        let mut pos = 8usize;
        while pos + 8 <= data.len() {
            let size = u32::from_be_bytes(data[pos..pos + 4].try_into().ok()?) as usize;
            let tag = &data[pos + 4..pos + 8];
            if tag == b"fcTL" {
                count += 1;
            }
            pos += 12 + size;
        }
        return Some(count);
    }
    None
}

// ---------- 変換経路データベース ----------
// 方式優先順位: 1=直接/ビットストリーム変換 2=可逆トランスコード・Recompression
// 3=Remux・Stream Copy 4=デコード後サンプル完全維持Lossless 5=高品質Lossy
// 理論上可能だが未実装の経路は status で明示し、実装済みと混同しない。
// 段階（stage）は次の3段階を基本とし、原理的に不可・別カテゴリは別枠で明示する:
//   Theoretical（理論上可能・未実装）/ ImplementedUnverified（実装済み・実測未検証）
//   / Verified（実装済み・実測検証済み）。部分的にしか検証できていない経路は
//   Verified に上げず ImplementedUnverified のまま verified 欄に検証範囲を書く。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RouteStage {
    /// 理論上可能・未実装
    Theoretical,
    /// 実装済み・実測未検証（部分検証を含む）
    ImplementedUnverified,
    /// 実装済み・実測検証済み
    Verified,
    /// 原理的に不可
    Impossible,
    /// 別カテゴリ（現像・ラスター化等の判断が必要）
    SeparateCategory,
}
impl RouteStage {
    pub fn label(&self) -> &'static str {
        match self {
            RouteStage::Theoretical => crate::i18n::t("k0202"),
            RouteStage::ImplementedUnverified => crate::i18n::t("k0203"),
            RouteStage::Verified => crate::i18n::t("k0204"),
            RouteStage::Impossible => crate::i18n::t("k0205"),
            RouteStage::SeparateCategory => crate::i18n::t("k0206"),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Route {
    pub stage: RouteStage,
    pub input: &'static str,
    pub output: &'static str,
    pub method: &'static str,
    pub priority: u8,
    pub engine: &'static str,
    pub library: &'static str,
    pub pixel_exact: &'static str,
    pub bitstream_restore: &'static str,
    pub metadata: &'static str,
    pub size_increase_possible: bool,
    pub status: &'static str,
    pub verified: &'static str,
}

const fn route(
    stage: RouteStage,
    input: &'static str,
    output: &'static str,
    method: &'static str,
    priority: u8,
    engine: &'static str,
    library: &'static str,
    pixel_exact: &'static str,
    bitstream_restore: &'static str,
    metadata: &'static str,
    size_increase_possible: bool,
    status: &'static str,
    verified: &'static str,
) -> Route {
    Route {
        stage,
        input,
        output,
        method,
        priority,
        engine,
        library,
        pixel_exact,
        bitstream_restore,
        metadata,
        size_increase_possible,
        status,
        verified,
    }
}

pub const ROUTES: &[Route] = &[
    // --- 画像: 直接変換・Recompression ---
    route(RouteStage::Verified, "*", "*", "同一形式コピー（再エンコードなし・バイト同一）", 1, "本体", "-", "完全一致", "完全一致（同一ファイル）", "完全保持", false, "実装済み", "実機検証済み"),
    route(RouteStage::Verified, "jpg", "jxl", "JPEG Recompression（可逆トランスコード）", 2, "cjxl", "libjxl", "完全一致（JPEGデータ保持）", "可能（djxlで元JPEGをバイト復元）", "EXIF等は復元データに含まれ保持", true, "実装済み", "実機検証済み（EXIF入り・プログレッシブ含む）"),
    route(RouteStage::Verified, "jxl", "jpg", "JPEG復元（Reconstructionデータから元JPEGを復元）", 2, "djxl", "libjxl", "完全一致（元JPEGそのもの）", "完全一致（元JPEG）", "完全保持", true, "実装済み（復元データがある場合のみ）", "実機検証済み"),
    route(RouteStage::ImplementedUnverified, "gif", "jxl", "cjxl Lossless（アニメーション全フレーム）", 4, "cjxl", "libjxl", "合成済みRGBAで完全一致（実測10/10フレーム）", "不可", "一部のみ", true, "実装済み", "部分検証: フレーム数・全フレーム画素は実測一致。表示時間・ループ回数は未検証"),
    route(RouteStage::ImplementedUnverified, "apng", "jxl", "cjxl Lossless（アニメーション全フレーム）", 4, "cjxl", "libjxl", "合成済みRGBAで最大±1差（ブレンド丸め。実測）", "不可", "一部のみ（ループ回数は保持されず）", true, "実装済み", "部分検証: フレーム数・表示時間・アルファは実測一致。ループ回数は不一致（3回→無限、切り分けは未検証）、合成画素は最大±1差"),
    route(RouteStage::Theoretical, "png", "png", "PNG最適化再圧縮（oxipng等）", 2, "未導入", "oxipng", "完全一致", "不可（バイト列は変わる）", "保持可能", false, "理論上可能・未実装（同一形式コピーを優先）", "未検証"),
    route(RouteStage::Theoretical, "jpg", "jpg", "JPEGロスレス回転・再圧縮最適化（jpegtran等）", 2, "未導入", "libjpeg-turbo", "完全一致", "不可", "保持可能", false, "理論上可能・未実装（同一形式コピーを優先）", "未検証"),
    route(RouteStage::Theoretical, "webp", "jxl", "WebP Losslessビットストリーム直接変換", 1, "-", "-", "不明", "不可", "不明", true, "理論上可能か不明・未実装（デコード後Losslessで代替）", "未検証"),
    // --- 画像: Lossless Encoding ---
    route(RouteStage::Verified, "*", "png", "PNG可逆圧縮（デコード→再エンコード）", 4, "ffmpeg", "libpng相当", "完全一致（16bitまで）", "不可", "保持保証なし", true, "実装済み", "実機検証済み"),
    route(RouteStage::Verified, "*", "webp", "WebP Lossless（デコード→再エンコード）", 4, "ffmpeg", "libwebp", "完全一致（8bitまで）", "不可", "保持保証なし", true, "実装済み", "実機検証済み"),
    route(RouteStage::Verified, "*", "tiff", "TIFF可逆保存（デコード→再エンコード）", 4, "ffmpeg", "libtiff相当", "完全一致（16bitまで）", "不可", "保持保証なし", true, "実装済み", "実機検証済み"),
    route(RouteStage::ImplementedUnverified, "*", "bmp", "BMP保存（デコード→再エンコード）", 4, "ffmpeg", "-", "完全一致（8bit、アルファは読み手依存）", "不可", "保持保証なし", true, "実装済み", "未検証"),
    route(RouteStage::Verified, "*", "jxl", "通常JXL Lossless（デコード→再エンコード）", 4, "ffmpeg", "libjxl", "完全一致（アルファ付きは微小変化の可能性）", "不可（JPEG入力でも元JPEGは復元不可）", "保持保証なし", true, "実装済み", "実機検証済み"),
    // --- 画像: Lossy ---
    route(RouteStage::Verified, "*", "jpg", "JPEG再圧縮（品質95）", 5, "ffmpeg", "mjpeg", "不一致（非可逆）", "不可", "保持保証なし", true, "実装済み", "実機検証済み"),
    route(RouteStage::Verified, "*", "gif", "GIFパレット量子化（256色）", 5, "ffmpeg", "-", "不一致（非可逆）", "不可", "保持保証なし", true, "実装済み", "実機検証済み"),
    route(RouteStage::Verified, "*", "avif", "AV1静止画（CRF12、RGB→YUV変換あり）", 5, "ffmpeg", "libaom-av1", "不一致（非可逆）", "不可", "保持保証なし", true, "実装済み", "実機検証済み"),
    route(RouteStage::Theoretical, "heic", "*", "HEICデコード→変換", 4, "未導入", "libheif", "デコード画素は維持可能", "不可", "保持可能", true, "理論上可能・未実装（ライセンス確認未了）", "未検証"),
    route(RouteStage::SeparateCategory, "raw", "*", "RAW現像", 5, "未導入", "LibRaw等", "センサーデータは維持不可", "不可", "一部のみ", true, "別カテゴリ・未実装（現像判断が必要）", "未検証"),
    route(RouteStage::SeparateCategory, "svg", "*", "SVGラスター化", 5, "未導入", "resvg等", "解像度指定が必要", "不可", "一部のみ", true, "別カテゴリ・未実装", "未検証"),
    // --- 動画: Remux・Stream Copy ---
    route(RouteStage::Verified, "*", "*", "同一コンテナ・同一コーデックはファイルコピー", 1, "本体", "-", "完全一致", "完全一致（同一ファイル）", "完全保持", false, "実装済み", "実機検証済み"),
    route(RouteStage::Verified, "video", "mp4/mkv/webm/mov", "Remux（映像ストリームコピー）", 3, "ffmpeg", "-", "完全一致（パケット列保持）", "映像ビットストリーム保持", "コンテナ固有情報は変化しうる", true, "実装済み", "実機検証済み（streamhash）"),
    route(RouteStage::Verified, "audio", "mp4/mkv/webm/mov", "音声Stream Copy（格納可能な場合）", 3, "ffmpeg", "-", "完全一致", "音声ビットストリーム保持", "保持を試みる", false, "実装済み", "実機検証済み"),
    route(RouteStage::ImplementedUnverified, "subtitle", "mkv", "字幕Stream Copy", 3, "ffmpeg", "-", "完全一致", "保持", "保持", false, "実装済み", "未検証"),
    route(RouteStage::Verified, "subtitle", "mp4/mov/webm", "テキスト字幕形式変換（mov_text/WebVTT）", 4, "ffmpeg", "-", "本文は保持、装飾は損失", "不可", "装飾・フォント指定は損失", true, "実装済み", "実機検証済み"),
    route(RouteStage::ImplementedUnverified, "chapter/attachment", "mkv/mp4/mov", "チャプター・添付コピー（対応コンテナのみ）", 3, "ffmpeg", "-", "完全一致", "保持", "保持を試みる", false, "実装済み", "未検証"),
    // --- 動画: コーデック変換 ---
    route(RouteStage::Impossible, "h264", "hevc", "直接ビットストリーム変換", 1, "-", "-", "-", "-", "-", false, "原理的に不可（一般的な直接変換は存在しない。再エンコード必須）", "-"),
    route(RouteStage::Impossible, "hevc", "h264", "直接ビットストリーム変換", 1, "-", "-", "-", "-", "-", false, "原理的に不可（再エンコード必須）", "-"),
    route(RouteStage::Impossible, "h264/hevc", "av1", "直接ビットストリーム変換", 1, "-", "-", "-", "-", "-", false, "原理的に不可（再エンコード必須）", "-"),
    route(RouteStage::Impossible, "vp9", "av1/hevc/h264", "直接ビットストリーム変換", 1, "-", "-", "-", "-", "-", false, "原理的に不可（再エンコード必須）", "-"),
    route(RouteStage::Verified, "video", "hevc", "H.265 Lossless Encoding（x265 lossless=1）", 4, "ffmpeg", "libx265", "完全一致（全フレームframemd5列＋ピクセルフォーマット/ビット深度/クロマ/色空間/色範囲を項目別判定）", "不可", "保持保証なし（HDR動的メタデータ不可）", true, "実装済み", "実機検証済み"),
    route(RouteStage::Verified, "video", "h264", "H.264 Lossless Encoding（x264 qp0）", 4, "ffmpeg", "libx264", "完全一致（全フレームframemd5列＋ピクセルフォーマット/ビット深度/クロマ/色空間/色範囲を項目別判定）", "不可", "保持保証なし", true, "実装済み", "実機検証済み"),
    route(RouteStage::Verified, "video", "av1", "AV1 Lossless Encoding（SVT-AV1 lossless=1）", 4, "ffmpeg", "libsvtav1", "完全一致（全フレームframemd5列＋ピクセルフォーマット/ビット深度/クロマ/色空間/色範囲を項目別判定）", "不可", "保持保証なし", true, "実装済み", "実機検証済み"),
    route(RouteStage::Verified, "video", "h264/hevc/av1", "高品質Lossy再エンコード（CRF指定）", 5, "ffmpeg", "libx264/libx265/libsvtav1", "不一致（非可逆）", "不可", "保持保証なし", true, "実装済み", "実機検証済み"),
    route(RouteStage::Theoretical, "video", "ffv1/prores", "FFV1/ProRes Lossless・中間コーデック出力", 4, "ffmpeg", "ffv1/prores", "完全一致可能（FFV1）", "不可", "保持可能", true, "理論上可能・未実装（出力コーデック選択肢に未追加）", "未検証"),
    // --- 音声 ---
    route(RouteStage::Verified, "flac/alac/pcm", "mp4/mov/mkv", "ALAC可逆トランスコード（サンプル完全保持）", 4, "ffmpeg", "alac", "音声サンプル完全一致（デコード後サンプル列比較で検証）", "不可", "保持を試みる", true, "実装済み", "実機検証済み（FLAC→ALAC 44,100サンプル一致）"),
    route(RouteStage::Verified, "aac/mp3/opus/vorbis/ac3等（非可逆音声）", "mp4/mov/mkv", "ALAC再符号化（非可逆音源からの再符号化。デコード後サンプルは完全保持するが失われた情報は戻らない。可逆変換ではない）", 4, "ffmpeg", "alac", "デコード後サンプルの保持を試みる（音源の非可逆性は解消しない）", "不可", "保持を試みる", true, "実装済み（Stream Copy可能な場合はコピーを優先）", "実機検証済み（Opus→ALACで表示判定とサンプル比較を実施。サンプル列は不一致として記録）"),
    route(RouteStage::Verified, "audio", "mp4/mkv/webm/mov", "AAC/Opus再エンコード（コピー不可時）", 5, "ffmpeg", "aac/libopus", "不一致（非可逆）", "不可", "保持を試みる", true, "実装済み", "実機検証済み"),
    route(RouteStage::Impossible, "aac/opus/mp3", "flac/alac", "Lossy音声の可逆化", 4, "-", "-", "元の音声は復元不可", "不可", "-", true, "原理的に不可（失われた情報は戻らない）", "-"),
];

pub fn routes_for(input: &str, output: &str) -> Vec<&'static Route> {
    ROUTES
        .iter()
        .filter(|r| {
            (r.input == "*" || r.input.split('/').any(|i| i == input))
                && (r.output == "*" || r.output.split('/').any(|o| o == output))
        })
        .collect()
}

pub fn priority_label(priority: u8) -> &'static str {
    match priority {
        1 => "1: 直接変換・ビットストリーム変換",
        2 => "2: 可逆トランスコード・Recompression",
        3 => "3: Remux・Stream Copy",
        4 => "4: Lossless Encoding（デコード後サンプル完全維持）",
        _ => "5: 高品質Lossy Encoding",
    }
}

pub fn routes_markdown() -> String {
    let mut out = String::from(
        "| 入力 | 出力 | 変換方式 | 優先順位 | エンジン/ライブラリ | 画素・サンプル完全一致 | 元ビットストリーム復元 | メタデータ | 容量増加の可能性 | 段階 | 実装状況 | 実機検証 |\n|---|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for r in ROUTES {
        out.push_str(&format!(
            "| {} | {} | {} | {} | {}/{} | {} | {} | {} | {} | {} | {} | {} |\n",
            r.input,
            r.output,
            r.method,
            priority_label(r.priority),
            r.engine,
            r.library,
            r.pixel_exact,
            r.bitstream_restore,
            r.metadata,
            if r.size_increase_possible { crate::i18n::t("k0207") } else { crate::i18n::t("k0208") },
            r.stage.label(),
            r.status,
            r.verified,
        ));
    }
    out
}

// ---------- 損失分析 ----------
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Dim {
    pub name: String,
    pub before: String,
    pub after: String,
    /// 保持 / 損失 / 損失の可能性 / 不明 / 非対応
    pub status: String,
}
fn dim(name: &str, before: impl Into<String>, after: impl Into<String>, status: &str) -> Dim {
    Dim {
        name: name.into(),
        before: before.into(),
        after: after.into(),
        status: status.into(),
    }
}

/// 音声トラック単位の処理（入力音声トラックの順序に対応）
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AudioAction {
    /// Stream Copy（最優先）
    Copy,
    /// ALACエンコード（デコード後サンプル完全保持。
    /// 音源が可逆なら可逆変換、非可逆音源なら「非可逆音源からの再符号化」）
    Alac,
    /// AAC再エンコード（非可逆）
    Aac,
    /// Opus再エンコード（非可逆、WebM用）
    Opus,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SubAction {
    None,
    Copy,
    MovText,
    WebVtt,
    Drop,
}

#[derive(Clone, Debug)]
pub struct Plan {
    /// None = ストリームコピー、Some(codec_name) = 再エンコード
    pub video_encode: Option<String>,
    pub audio_reencode: bool,
    pub subtitle: SubAction,
    pub drop_attachments: bool,
    pub drop_data: bool,
    pub method: String,
    /// 同一形式ファイルコピー（再エンコードなし）
    pub copy_file: bool,
    /// JPEG→JXL JPEG Recompression（cjxl）
    pub jpeg_recompression: bool,
    /// JXL→JPEG 復元（djxl）
    pub jxl_restore_jpeg: bool,
    /// GIF/APNG→JXL cjxl Losslessアニメーション
    pub cjxl_lossless: bool,
    /// 動画Lossless Encoding（画素完全一致）
    pub video_lossless: bool,
    /// ALACエンコードを行うか（デコード後サンプル完全保持。
    /// 音源自体の可逆性は audio_alac_lossy_source で別判定する）
    pub audio_lossless_encode: bool,
    /// 音声トラック単位の処理（入力順）
    pub audio_actions: Vec<AudioAction>,
    /// ALAC化するトラックに非可逆音源（AAC/MP3/Opus等）が含まれるか。
    /// true の場合「可逆変換」とは表示せず「非可逆音源からの再符号化」と表示する
    pub audio_alac_lossy_source: bool,
    /// ALAC化するトラックに可逆性不明の音源が含まれるか
    pub audio_alac_unknown_source: bool,
}
impl Default for Plan {
    fn default() -> Self {
        Plan {
            video_encode: None,
            audio_reencode: false,
            subtitle: SubAction::None,
            drop_attachments: false,
            drop_data: false,
            method: String::new(),
            copy_file: false,
            jpeg_recompression: false,
            jxl_restore_jpeg: false,
            cjxl_lossless: false,
            video_lossless: false,
            audio_lossless_encode: false,
            audio_actions: Vec::new(),
            audio_alac_lossy_source: false,
            audio_alac_unknown_source: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Analysis {
    pub input: PathBuf,
    pub kind: MediaKind,
    pub in_format: String,
    pub out_format: String,
    pub summary: String,
    pub method: String,
    pub losses: Vec<String>,
    pub dims: Vec<Dim>,
    pub needs_permission: bool,
    pub unsupported: Option<String>,
    /// 方式選択が必要なため実行をブロックする理由（勝手に別方式へ落とさない）
    #[serde(default)]
    pub blocked: Option<String>,
    pub signature: String,
    #[serde(skip)]
    pub plan: Plan,
    #[serde(skip)]
    pub probe: Option<Probe>,
}
impl Analysis {
    fn unsupported(input: &Path, kind: MediaKind, out_format: &str, reason: String) -> Self {
        Analysis {
            input: input.to_path_buf(),
            kind,
            in_format: ext_lower(input),
            out_format: out_format.to_string(),
            summary: crate::i18n::tf("k0021", &[format!("{}", reason)]),
            method: crate::i18n::t("k0209").into(),
            losses: vec![],
            dims: vec![],
            needs_permission: false,
            unsupported: Some(reason),
            blocked: None,
            signature: format!("unsupported:{}", ext_lower(input)),
            plan: Plan::default(),
            probe: None,
        }
    }
    pub fn losses_label(&self) -> String {
        if self.losses.is_empty() {
            crate::i18n::t("k0208").into()
        } else {
            self.losses.join(" / ")
        }
    }
}

fn push_loss(losses: &mut Vec<String>, l: &str) {
    if !losses.iter().any(|x| x == l) {
        losses.push(l.to_string());
    }
}
/// 許可が要る損失か（LOSSLESS/REMUX/PIXEL-PRESERVED単独なら不要）
fn needs_permission(losses: &[String]) -> bool {
    losses.iter().any(|l| {
        !matches!(
            l.as_str(),
            "LOSSLESS" | "REMUX" | "PIXEL-PRESERVED"
        )
    })
}

#[derive(Clone, Debug, Default)]
pub struct AnalysisContext {
    pub encoders: HashSet<String>,
    pub has_cjxl: bool,
    pub has_djxl: bool,
    /// JXL入力にJPEG復元データがあるか（jxlinfoで確認。None=未確認）
    pub jxl_reconstruction: Option<bool>,
}
impl AnalysisContext {
    pub fn from_engine(engine: &Engine, path: &Path, settings: &Settings) -> Self {
        let jxl_reconstruction =
            if ext_lower(path) == "jxl" && settings.out_format.to_lowercase() == "jpg" {
                engine.jxlinfo.as_ref().and_then(|info| {
                    run_capture_combined(info, &[&path.to_string_lossy()])
                        .ok()
                        .map(|o| o.contains("JPEG bitstream reconstruction data available"))
                })
            } else {
                None
            };
        AnalysisContext {
            encoders: engine.encoders.clone(),
            has_cjxl: engine.cjxl.is_some(),
            has_djxl: engine.djxl.is_some(),
            jxl_reconstruction,
        }
    }
}

pub fn analyze(engine: &Engine, path: &Path, kind: MediaKind, settings: &Settings) -> Analysis {
    let ext = ext_lower(path);
    if let Some(reason) = separate_category_reason(&ext) {
        return Analysis::unsupported(path, kind, &settings.out_format, reason.to_string());
    }
    if !is_supported_input_ext(kind, &ext) {
        return Analysis::unsupported(
            path,
            kind,
            &settings.out_format,
            crate::i18n::tf("k0113", &[format!("{}", ext), format!("{}", kind.label())]),
        );
    }
    // 画像はフレーム数を数える（アニメーション判定）。動画は数えない（重いため）。
    match probe(engine, path, kind == MediaKind::Image) {
        Ok(p) => analyze_probe_ctx(
            path,
            kind,
            settings,
            p,
            &AnalysisContext::from_engine(engine, path, settings),
        ),
        Err(e) => Analysis::unsupported(path, kind, &settings.out_format, e),
    }
}

pub fn analyze_probe(
    path: &Path,
    kind: MediaKind,
    settings: &Settings,
    p: Probe,
    encoders: &HashSet<String>,
) -> Analysis {
    analyze_probe_ctx(
        path,
        kind,
        settings,
        p,
        &AnalysisContext {
            encoders: encoders.clone(),
            ..Default::default()
        },
    )
}

pub fn analyze_probe_ctx(
    path: &Path,
    kind: MediaKind,
    settings: &Settings,
    p: Probe,
    ctx: &AnalysisContext,
) -> Analysis {
    match kind {
        MediaKind::Image => analyze_image(path, settings, p, ctx),
        MediaKind::Video => analyze_video(path, settings, p, ctx),
    }
}

fn encoder_for_image_format(fmt: &str) -> Option<&'static str> {
    match fmt {
        "png" => Some("png"),
        "jpg" => Some("mjpeg"),
        "webp" => Some("libwebp"),
        "gif" => Some("gif"),
        "bmp" => Some("bmp"),
        "tiff" => Some("tiff"),
        "avif" => Some("libaom-av1"),
        "jxl" => Some("libjxl"),
        _ => None,
    }
}

fn normalized_image_format(path: &Path, codec: &str) -> String {
    let ext = ext_lower(path);
    match ext.as_str() {
        "jpg" | "jpeg" => "jpg".into(),
        "tif" | "tiff" => "tiff".into(),
        "png" | "webp" | "gif" | "bmp" | "avif" | "jxl" | "apng" => ext,
        _ => match codec {
            "mjpeg" => "jpg".into(),
            "jpegxl" => "jxl".into(),
            other => other.to_string(),
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn image_special_analysis(
    path: &Path,
    v: &StreamInfo,
    out: &str,
    method: String,
    losses: Vec<String>,
    dims: Vec<Dim>,
    blocked: Option<String>,
    plan: Plan,
    probe: Probe,
) -> Analysis {
    let needs = needs_permission(&losses);
    Analysis {
        input: path.to_path_buf(),
        kind: MediaKind::Image,
        in_format: v.codec_name.clone(),
        out_format: out.to_string(),
        summary: format!(
            "{} {}x{} -> {}",
            v.codec_name,
            v.width.unwrap_or(0),
            v.height.unwrap_or(0),
            out.to_uppercase()
        ),
        signature: format!("image:{}->{}:{}", v.codec_name, out, method),
        method,
        losses,
        dims,
        needs_permission: needs,
        unsupported: None,
        blocked,
        plan,
        probe: Some(probe),
    }
}

fn analyze_image(
    path: &Path,
    settings: &Settings,
    p: Probe,
    ctx: &AnalysisContext,
) -> Analysis {
    let encoders = &ctx.encoders;
    let out = settings.out_format.to_lowercase();
    let v = match p.video() {
        Some(v) => v.clone(),
        None => {
            return Analysis::unsupported(
                path,
                MediaKind::Image,
                &out,
                crate::i18n::t("k0210").into(),
            )
        }
    };
    // --- 非再エンコード方式を最優先で判定（優先順位1〜2） ---
    let in_fmt = normalized_image_format(path, &v.codec_name);
    let res0 = format!("{}x{}", v.width.unwrap_or(0), v.height.unwrap_or(0));
    // 優先順位1: 同一形式コピー
    if in_fmt == out {
        return image_special_analysis(
            path,
            &v,
            &out,
            crate::i18n::t("k0211").into(),
            vec!["LOSSLESS".into()],
            vec![
                dim(crate::i18n::t("k0212"), res0.clone(), res0, crate::i18n::t("k0213")),
                dim(crate::i18n::t("k0214"), "-", priority_label(1), crate::i18n::t("k0213")),
                dim(crate::i18n::t("k0215"), crate::i18n::t("k0216"), crate::i18n::t("k0217"), crate::i18n::t("k0213")),
                dim(crate::i18n::t("k0218"), crate::i18n::t("k0207"), crate::i18n::t("k0219"), crate::i18n::t("k0213")),
                dim(crate::i18n::t("k0220"), crate::i18n::t("k0221"), crate::i18n::t("k0222"), crate::i18n::t("k0213")),
            ],
            None,
            Plan { copy_file: true, ..Default::default() },
            p,
        );
    }
    // JPEG -> JXL: JPEG Recompression最優先
    if in_fmt == "jpg" && out == "jxl" && settings.jxl_method != JxlMethod::Lossless {
        if !ctx.has_cjxl {
            return image_special_analysis(
                path,
                &v,
                &out,
                crate::i18n::t("k0223").into(),
                vec![],
                vec![
                    dim(crate::i18n::t("k0212"), res0.clone(), res0, crate::i18n::t("k0213")),
                    dim(
                        crate::i18n::t("k0224"),
                        "JPEG",
                        crate::i18n::t("k0225"),
                        crate::i18n::t("k0197"),
                    ),
                    dim(
                        crate::i18n::t("k0226"),
                        "-",
                        crate::i18n::t("k0227"),
                        crate::i18n::t("k0197"),
                    ),
                ],
                Some(
                    crate::i18n::t("k0228")
                        .into(),
                ),
                Plan::default(),
                p,
            );
        }
        return image_special_analysis(
            path,
            &v,
            &out,
            crate::i18n::t("k0189").into(),
            vec!["LOSSLESS".into(), "PIXEL-PRESERVED".into()],
            vec![
                dim(crate::i18n::t("k0212"), res0.clone(), res0, crate::i18n::t("k0213")),
                dim(crate::i18n::t("k0214"), "-", priority_label(2), crate::i18n::t("k0213")),
                dim(crate::i18n::t("k0229"), crate::i18n::t("k0230"), crate::i18n::t("k0231"), crate::i18n::t("k0213")),
                dim(
                    crate::i18n::t("k0232"),
                    crate::i18n::t("k0233"),
                    if ctx.has_djxl {
                        crate::i18n::t("k0234")
                    } else {
                        crate::i18n::t("k0235")
                    },
                    if ctx.has_djxl { crate::i18n::t("k0213") } else { crate::i18n::t("k0197") },
                ),
                dim(crate::i18n::t("k0236"), crate::i18n::t("k0237"), crate::i18n::t("k0238"), crate::i18n::t("k0213")),
                dim(crate::i18n::t("k0220"), crate::i18n::t("k0221"), crate::i18n::t("k0239"), crate::i18n::t("k0213")),
            ],
            None,
            Plan { jpeg_recompression: true, ..Default::default() },
            p,
        );
    }
    // 明示RecompressionだがJPEG入力でない
    if out == "jxl" && settings.jxl_method == JxlMethod::JpegRecompression && in_fmt != "jpg" {
        return image_special_analysis(
            path,
            &v,
            &out,
            crate::i18n::t("k0240").into(),
            vec![],
            vec![dim(
                crate::i18n::t("k0224"),
                in_fmt.clone(),
                crate::i18n::t("k0241"),
                crate::i18n::t("k0197"),
            )],
            Some(crate::i18n::t("k0242").into()),
            Plan::default(),
            p,
        );
    }
    // JXL -> JPEG: 復元データがあれば元JPEGを復元（再エンコードしない）
    if in_fmt == "jxl" && out == "jpg" {
        match ctx.jxl_reconstruction {
            Some(true) if ctx.has_djxl => {
                return image_special_analysis(
                    path,
                    &v,
                    &out,
                    crate::i18n::t("k0243").into(),
                    vec!["LOSSLESS".into(), "PIXEL-PRESERVED".into()],
                    vec![
                        dim(crate::i18n::t("k0212"), res0.clone(), res0, crate::i18n::t("k0213")),
                        dim(crate::i18n::t("k0214"), "-", priority_label(2), crate::i18n::t("k0213")),
                        dim(crate::i18n::t("k0215"), crate::i18n::t("k0244"), crate::i18n::t("k0245"), crate::i18n::t("k0213")),
                        dim(crate::i18n::t("k0236"), crate::i18n::t("k0246"), crate::i18n::t("k0247"), crate::i18n::t("k0213")),
                        dim(crate::i18n::t("k0220"), crate::i18n::t("k0248"), crate::i18n::t("k0249"), crate::i18n::t("k0213")),
                    ],
                    None,
                    Plan { jxl_restore_jpeg: true, ..Default::default() },
                    p,
                );
            }
            Some(true) => {
                return image_special_analysis(
                    path,
                    &v,
                    &out,
                    crate::i18n::t("k0250").into(),
                    vec![],
                    vec![dim(
                        crate::i18n::t("k0224"),
                        crate::i18n::t("k0251"),
                        crate::i18n::t("k0252"),
                        crate::i18n::t("k0197"),
                    )],
                    Some(crate::i18n::t("k0253").into()),
                    Plan::default(),
                    p,
                );
            }
            _ => {}
        }
    }
    // GIF/APNGアニメーション -> JXL: cjxl Losslessで全フレーム保持
    let frames0 = v.nb_frames.unwrap_or(1);
    if (in_fmt == "gif" || in_fmt == "apng")
        && out == "jxl"
        && frames0 > 1
        && ctx.has_cjxl
        && settings.jxl_method == JxlMethod::Auto
    {
        return image_special_analysis(
            path,
            &v,
            &out,
            crate::i18n::t("k0254").into(),
            vec!["UNKNOWN".into()],
            vec![
                dim(crate::i18n::t("k0212"), res0.clone(), res0, crate::i18n::t("k0213")),
                dim(crate::i18n::t("k0214"), "-", priority_label(4), crate::i18n::t("k0213")),
                dim(crate::i18n::t("k0255"), crate::i18n::tf("k0114", &[format!("{}", frames0)]), crate::i18n::tf("k0115", &[format!("{}", frames0)]), crate::i18n::t("k0213")),
                dim(crate::i18n::t("k0256"), crate::i18n::t("k0207"), crate::i18n::t("k0257"), crate::i18n::t("k0197")),
                dim(crate::i18n::t("k0258"), crate::i18n::t("k0207"), crate::i18n::t("k0259"), crate::i18n::t("k0260")),
                dim(crate::i18n::t("k0261"), crate::i18n::t("k0262"), crate::i18n::t("k0263"), crate::i18n::t("k0197")),
                dim(crate::i18n::t("k0264"), crate::i18n::t("k0207"), crate::i18n::t("k0265"), crate::i18n::t("k0260")),
                dim(crate::i18n::t("k0220"), crate::i18n::t("k0221"), crate::i18n::t("k0266"), crate::i18n::t("k0213")),
            ],
            None,
            Plan { cjxl_lossless: true, ..Default::default() },
            p,
        );
    }
    if let Some(enc) = encoder_for_image_format(&out) {
        if !encoders.is_empty() && !encoders.contains(enc) {
            return Analysis::unsupported(
                path,
                MediaKind::Image,
                &out,
                crate::i18n::tf("k0116", &[format!("{}", enc)]),
            );
        }
    }
    let alpha = v.has_alpha();
    let depth = v.bit_depth();
    let frames = v.nb_frames.unwrap_or(1);
    let animated = frames > 1;
    let mut losses: Vec<String> = Vec::new();
    let mut dims: Vec<Dim> = Vec::new();
    let res = format!(
        "{}x{}",
        v.width.unwrap_or(0),
        v.height.unwrap_or(0)
    );
    dims.push(dim(crate::i18n::t("k0212"), res.clone(), res, crate::i18n::t("k0213")));
    dims.push(dim(
        crate::i18n::t("k0267"),
        v.pix_fmt.clone().unwrap_or_else(|| crate::i18n::t("k0197").into()),
        crate::i18n::t("k0268"),
        if out == "jpg" || out == "gif" || out == "avif" {
            crate::i18n::t("k0269")
        } else {
            crate::i18n::t("k0213")
        },
    ));

    // アルファ
    match out.as_str() {
        "jpg" => {
            if alpha {
                push_loss(&mut losses, "ALPHA-LOSS");
                dims.push(dim(
                    crate::i18n::t("k0270"),
                    crate::i18n::t("k0207"),
                    crate::i18n::tf("k0117", &[format!("{}", if settings.bg_white { crate::i18n::t("k0430") } else { crate::i18n::t("k0431") })]),
                    crate::i18n::t("k0269"),
                ));
            } else {
                dims.push(dim(crate::i18n::t("k0270"), crate::i18n::t("k0208"), crate::i18n::t("k0208"), crate::i18n::t("k0213")));
            }
        }
        "avif" => {
            if alpha {
                push_loss(&mut losses, "ALPHA-LOSS");
                dims.push(dim(
                    crate::i18n::t("k0270"),
                    crate::i18n::t("k0207"),
                    crate::i18n::t("k0271"),
                    crate::i18n::t("k0269"),
                ));
            } else {
                dims.push(dim(crate::i18n::t("k0270"), crate::i18n::t("k0208"), crate::i18n::t("k0208"), crate::i18n::t("k0213")));
            }
        }
        "gif" => {
            dims.push(dim(
                crate::i18n::t("k0270"),
                if alpha { crate::i18n::t("k0207") } else { crate::i18n::t("k0208") },
                crate::i18n::t("k0272"),
                if alpha { crate::i18n::t("k0260") } else { crate::i18n::t("k0213") },
            ));
            if alpha {
                push_loss(&mut losses, "ALPHA-LOSS");
            }
        }
        "bmp" => {
            dims.push(dim(
                crate::i18n::t("k0270"),
                if alpha { crate::i18n::t("k0207") } else { crate::i18n::t("k0208") },
                crate::i18n::t("k0273"),
                if alpha { crate::i18n::t("k0197") } else { crate::i18n::t("k0213") },
            ));
            if alpha {
                push_loss(&mut losses, "UNKNOWN");
            }
        }
        _ => {
            dims.push(dim(
                crate::i18n::t("k0270"),
                if alpha { crate::i18n::t("k0207") } else { crate::i18n::t("k0208") },
                if alpha { crate::i18n::t("k0213") } else { crate::i18n::t("k0208") },
                crate::i18n::t("k0213"),
            ));
        }
    }

    // ビット深度
    let out_depth_cap: u32 = match out.as_str() {
        "jpg" | "gif" | "webp" | "bmp" => 8,
        "avif" => 10,
        _ => 16, // png / tiff / jxl
    };
    if depth > out_depth_cap {
        push_loss(&mut losses, "BIT-DEPTH-LOSS");
        dims.push(dim(
            crate::i18n::t("k0274"),
            format!("{depth}bit"),
            format!("{out_depth_cap}bit"),
            crate::i18n::t("k0269"),
        ));
    } else {
        dims.push(dim(
            crate::i18n::t("k0274"),
            format!("{depth}bit"),
            format!("{depth}bit"),
            crate::i18n::t("k0213"),
        ));
    }

    // フレーム
    if animated {
        match out.as_str() {
            "webp" | "gif" => {
                dims.push(dim(
                    crate::i18n::t("k0255"),
                    crate::i18n::tf("k0114", &[format!("{}", frames)]),
                    crate::i18n::tf("k0118", &[format!("{}", frames)]),
                    crate::i18n::t("k0213"),
                ));
                dims.push(dim(
                    crate::i18n::t("k0275"),
                    crate::i18n::t("k0207"),
                    crate::i18n::t("k0276"),
                    crate::i18n::t("k0197"),
                ));
                push_loss(&mut losses, "UNKNOWN");
            }
            _ => {
                push_loss(&mut losses, "FRAME-LOSS");
                dims.push(dim(
                    crate::i18n::t("k0255"),
                    crate::i18n::tf("k0114", &[format!("{}", frames)]),
                    crate::i18n::t("k0277"),
                    crate::i18n::t("k0269"),
                ));
            }
        }
    } else {
        dims.push(dim(crate::i18n::t("k0255"), crate::i18n::t("k0278"), crate::i18n::t("k0278"), crate::i18n::t("k0213")));
    }

    // 圧縮方式
    let method = match out.as_str() {
        "jpg" => {
            push_loss(&mut losses, "LOSSY");
            crate::i18n::tf("k0119", &[format!("{}", settings.jpg_quality)])
        }
        "gif" => {
            push_loss(&mut losses, "LOSSY");
            push_loss(&mut losses, "COLOR-LOSS");
            crate::i18n::t("k0279").into()
        }
        "avif" => {
            push_loss(&mut losses, "LOSSY");
            push_loss(&mut losses, "COLOR-LOSS");
            crate::i18n::t("k0280").into()
        }
        "webp" => "WebP Lossless".into(),
        "jxl" => {
            if alpha {
                push_loss(&mut losses, "UNKNOWN");
                crate::i18n::t("k0281").into()
            } else {
                crate::i18n::t("k0190").into()
            }
        }
        "png" => crate::i18n::t("k0282").into(),
        "tiff" => crate::i18n::t("k0283").into(),
        "bmp" => crate::i18n::t("k0284").into(),
        _ => crate::i18n::t("k0285").into(),
    };
    dims.push(dim(
        crate::i18n::t("k0286"),
        v.codec_name.clone(),
        method.clone(),
        if losses.iter().any(|l| l == "LOSSY") {
            crate::i18n::t("k0269")
        } else {
            crate::i18n::t("k0213")
        },
    ));

    // 色空間・メタデータ
    dims.push(dim(
        crate::i18n::t("k0287"),
        v.color_space.clone().unwrap_or_else(|| crate::i18n::t("k0197").into()),
        crate::i18n::t("k0288"),
        crate::i18n::t("k0260"),
    ));
    push_loss(&mut losses, "METADATA-LOSS");
    dims.push(dim(
        crate::i18n::t("k0218"),
        crate::i18n::t("k0289"),
        crate::i18n::t("k0290"),
        crate::i18n::t("k0260"),
    ));

    // 画素保持ラベル
    let pixel_preserved = matches!(out.as_str(), "png" | "webp" | "tiff" | "bmp" | "jxl")
        && depth <= out_depth_cap
        && !(out == "jxl" && alpha)
        && !(out == "bmp" && alpha)
        && !animated;
    if pixel_preserved {
        push_loss(&mut losses, "PIXEL-PRESERVED");
    }
    if animated && matches!(out.as_str(), "webp") && depth <= 8 {
        push_loss(&mut losses, "PIXEL-PRESERVED");
    }

    let needs = needs_permission(&losses);
    let signature = format!(
        "image:{}->{}:{}",
        v.codec_name,
        out,
        losses.join(",")
    );
    Analysis {
        input: path.to_path_buf(),
        kind: MediaKind::Image,
        in_format: v.codec_name.clone(),
        out_format: out.clone(),
        summary: format!(
            "{} {} {} -> {}",
            v.codec_name,
            format!("{}x{}", v.width.unwrap_or(0), v.height.unwrap_or(0)),
            if animated {
                crate::i18n::tf("k0114", &[format!("{}", frames)])
            } else {
                String::new()
            },
            out.to_uppercase()
        ),
        method,
        losses,
        dims,
        needs_permission: needs,
        unsupported: None,
        blocked: None,
        signature,
        plan: Plan {
            method: String::new(),
            ..Default::default()
        },
        probe: Some(p),
    }
}

// ---------- 動画分析 ----------
fn container_video_codecs(container: &str) -> &'static [&'static str] {
    match container {
        "mp4" | "mov" => &["h264", "hevc", "av1", "mpeg4", "mjpeg"],
        "mkv" => &[
            "h264", "hevc", "av1", "vp8", "vp9", "mpeg2video", "mpeg4", "mjpeg", "prores",
            "ffv1", "theora", "vc1", "wmv3",
        ],
        "webm" => &["vp8", "vp9", "av1"],
        _ => &[],
    }
}
fn container_audio_codecs(container: &str) -> &'static [&'static str] {
    match container {
        "mp4" | "mov" => &["aac", "mp3", "alac", "ac3", "eac3"],
        "mkv" => &[
            "aac", "mp3", "flac", "opus", "vorbis", "ac3", "eac3", "dts", "pcm_s16le",
            "pcm_s24le", "pcm_s32le", "pcm_f32le", "alac", "wmav2", "truehd",
        ],
        "webm" => &["opus", "vorbis"],
        _ => &[],
    }
}

fn analyze_video(
    path: &Path,
    settings: &Settings,
    p: Probe,
    ctx: &AnalysisContext,
) -> Analysis {
    let encoders = &ctx.encoders;
    let out = settings.out_format.to_lowercase();
    let v = match p.video() {
        Some(v) => v.clone(),
        None => {
            return Analysis::unsupported(
                path,
                MediaKind::Video,
                &out,
                crate::i18n::t("k0291").into(),
            )
        }
    };
    // 優先順位1: 同一コンテナ・同一コーデックはファイルコピー（再エンコード・Remuxなし）
    let in_ext = ext_lower(path);
    let same_container = in_ext == out || (in_ext == "m4v" && out == "mp4" && false);
    let codec_matches = match settings.video_codec.codec_name() {
        None => true,
        Some(c) => c == v.codec_name && !settings.video_codec.is_lossless(),
    };
    if same_container && codec_matches {
        let res0 = format!("{}x{}", v.width.unwrap_or(0), v.height.unwrap_or(0));
        return Analysis {
            input: path.to_path_buf(),
            kind: MediaKind::Video,
            in_format: format!("{}/{}", p.format_name, v.codec_name),
            out_format: out.clone(),
            summary: format!("{} {} -> {}", v.codec_name, res0, out.to_uppercase()),
            method: crate::i18n::t("k0292").into(),
            losses: vec!["LOSSLESS".into()],
            dims: vec![
                dim(crate::i18n::t("k0212"), res0.clone(), res0, crate::i18n::t("k0213")),
                dim(crate::i18n::t("k0214"), "-", priority_label(1), crate::i18n::t("k0213")),
                dim(crate::i18n::t("k0293"), crate::i18n::t("k0294"), crate::i18n::t("k0295"), crate::i18n::t("k0213")),
                dim(crate::i18n::t("k0264"), crate::i18n::t("k0207"), crate::i18n::t("k0219"), crate::i18n::t("k0213")),
                dim(crate::i18n::t("k0220"), crate::i18n::t("k0221"), crate::i18n::t("k0222"), crate::i18n::t("k0213")),
            ],
            needs_permission: false,
            unsupported: None,
            blocked: None,
            signature: format!("video:{}->{}:copy", v.codec_name, out),
            plan: Plan { copy_file: true, ..Default::default() },
            probe: Some(p),
        };
    }
    // コンテナ×明示コーデックの可否
    if out == "webm" {
        if let Some(c) = settings.video_codec.codec_name() {
            if c != "av1" {
                return Analysis::unsupported(
                    path,
                    MediaKind::Video,
                    &out,
                    crate::i18n::tf("k0120", &[format!("{}", settings.video_codec.label())]),
                );
            }
        }
    }
    if out == "mov" && settings.video_codec.codec_name() == Some("av1") {
        return Analysis::unsupported(
            path,
            MediaKind::Video,
            &out,
            crate::i18n::t("k0296").into(),
        );
    }

    let mut losses: Vec<String> = Vec::new();
    let mut dims: Vec<Dim> = Vec::new();
    let mut plan = Plan::default();

    // 映像計画
    let target_codec: Option<&str> = settings.video_codec.codec_name();
    let copyable = container_video_codecs(&out).contains(&v.codec_name.as_str());
    let encode_to: Option<String> = match target_codec {
        Some(c) if c == v.codec_name && copyable => None,
        Some(c) => Some(c.to_string()),
        None => {
            if copyable {
                None
            } else {
                // 自動: コンテナ既定コーデックへ再エンコード（許可ゲート付き）
                Some(
                    match out.as_str() {
                        "webm" => "av1",
                        _ => "h264",
                    }
                    .to_string(),
                )
            }
        }
    };
    if let Some(enc_codec) = &encode_to {
        let enc_name = match enc_codec.as_str() {
            "h264" => "libx264",
            "hevc" => "libx265",
            "av1" => "libsvtav1",
            _ => "",
        };
        if !encoders.is_empty() && !encoders.contains(enc_name) {
            return Analysis::unsupported(
                path,
                MediaKind::Video,
                &out,
                crate::i18n::tf("k0116", &[format!("{}", enc_name)]),
            );
        }
    }
    plan.video_encode = encode_to.clone();
    plan.video_lossless = encode_to.is_some() && settings.video_codec.is_lossless();

    let res = format!("{}x{}", v.width.unwrap_or(0), v.height.unwrap_or(0));
    dims.push(dim(crate::i18n::t("k0212"), res.clone(), res, crate::i18n::t("k0213")));
    let fps_s = v
        .fps()
        .map(|f| format!("{f:.3}fps"))
        .unwrap_or_else(|| crate::i18n::t("k0197").into());
    dims.push(dim(crate::i18n::t("k0297"), fps_s.clone(), fps_s, crate::i18n::t("k0213")));

    if let Some(enc) = &encode_to {
        if plan.video_lossless {
            push_loss(&mut losses, "LOSSLESS");
            dims.push(dim(
                crate::i18n::t("k0298"),
                v.codec_name.clone(),
                crate::i18n::tf("k0121", &[format!("{}", enc)]),
                crate::i18n::t("k0213"),
            ));
            dims.push(dim(crate::i18n::t("k0214"), "-", priority_label(4), crate::i18n::t("k0213")));
            dims.push(dim(
                crate::i18n::t("k0220"),
                crate::i18n::t("k0221"),
                crate::i18n::t("k0299"),
                crate::i18n::t("k0213"),
            ));
        } else {
            push_loss(&mut losses, "LOSSY");
            let crf = match enc.as_str() {
                "h264" => settings.crf_h264,
                "hevc" => settings.crf_h265,
                _ => settings.crf_av1,
            };
            dims.push(dim(
                crate::i18n::t("k0298"),
                v.codec_name.clone(),
                crate::i18n::tf("k0122", &[format!("{}", enc), format!("{}", crf)]),
                crate::i18n::t("k0269"),
            ));
            dims.push(dim(crate::i18n::t("k0214"), "-", priority_label(5), crate::i18n::t("k0269")));
        }
        if enc != &v.codec_name {
            dims.push(dim(
                crate::i18n::t("k0300"),
                format!("{}→{}", v.codec_name, enc),
                crate::i18n::t("k0301"),
                crate::i18n::t("k0197"),
            ));
        }
        if v.has_alpha() {
            push_loss(&mut losses, "ALPHA-LOSS");
            dims.push(dim(crate::i18n::t("k0302"), crate::i18n::t("k0207"), crate::i18n::t("k0303"), crate::i18n::t("k0269")));
        }
        let depth = v.bit_depth();
        if depth > 8 && enc == "h264" {
            push_loss(&mut losses, "BIT-DEPTH-LOSS");
            dims.push(dim(
                crate::i18n::t("k0274"),
                format!("{depth}bit"),
                "8bit（libx264）",
                crate::i18n::t("k0269"),
            ));
        } else {
            dims.push(dim(
                crate::i18n::t("k0274"),
                format!("{depth}bit"),
                format!("{depth}bit"),
                crate::i18n::t("k0213"),
            ));
        }
        // ピクセルフォーマット・クロマ（Losslessでも変換が挟まれば画素保持の範囲が変わる）
        let enc_pix_fmt = if enc == "h264" {
            "yuv420p"
        } else if depth > 8 {
            "yuv420p10le"
        } else {
            "yuv420p"
        };
        let in_pix = v.pix_fmt.clone().unwrap_or_else(|| crate::i18n::t("k0197").into());
        let chroma_in = v.chroma_subsampling();
        let chroma_out = chroma_subsampling_of(enc_pix_fmt);
        if plan.video_lossless && chroma_in != chroma_out && chroma_in != crate::i18n::t("k0197") {
            push_loss(&mut losses, "COLOR-LOSS");
            dims.push(dim(
                crate::i18n::t("k0304"),
                format!("{in_pix}（{chroma_in}）"),
                crate::i18n::tf("k0123", &[format!("{}", enc_pix_fmt), format!("{}", chroma_out)]),
                crate::i18n::t("k0269"),
            ));
        } else {
            dims.push(dim(
                crate::i18n::t("k0304"),
                format!("{in_pix}（{chroma_in}）"),
                format!("{enc_pix_fmt}（{chroma_out}）"),
                if in_pix == enc_pix_fmt { crate::i18n::t("k0213") } else { crate::i18n::t("k0197") },
            ));
        }
        dims.push(dim(
            crate::i18n::t("k0305"),
            tag_label(v.color_range.as_deref()),
            crate::i18n::t("k0306"),
            crate::i18n::t("k0197"),
        ));
        if v.is_hdr() && !plan.video_lossless {
            push_loss(&mut losses, "HDR-LOSS");
            push_loss(&mut losses, "UNKNOWN");
            dims.push(dim(
                crate::i18n::t("k0307"),
                v.color_transfer.clone().unwrap_or_default(),
                crate::i18n::t("k0308"),
                crate::i18n::t("k0197"),
            ));
        }
        dims.push(dim(
            crate::i18n::t("k0287"),
            format!(
                "{}/{}/{}",
                v.color_primaries.clone().unwrap_or_else(|| "?".into()),
                v.color_transfer.clone().unwrap_or_else(|| "?".into()),
                v.color_space.clone().unwrap_or_else(|| "?".into())
            ),
            crate::i18n::t("k0309"),
            crate::i18n::t("k0197"),
        ));
        if !plan.video_lossless {
            push_loss(&mut losses, "UNKNOWN");
        }
    } else {
        dims.push(dim(
            crate::i18n::t("k0298"),
            v.codec_name.clone(),
            crate::i18n::tf("k0124", &[format!("{}", v.codec_name)]),
            crate::i18n::t("k0213"),
        ));
        dims.push(dim(
            crate::i18n::t("k0274"),
            format!("{}bit", v.bit_depth()),
            format!("{}bit", v.bit_depth()),
            crate::i18n::t("k0213"),
        ));
        if v.is_hdr() {
            dims.push(dim(
                crate::i18n::t("k0307"),
                v.color_transfer.clone().unwrap_or_default(),
                crate::i18n::t("k0310"),
                crate::i18n::t("k0213"),
            ));
        }
    }

    // 音声計画（トラック単位）
    // 優先順位: ①格納可能ならStream Copy ②格納不可でALAC格納可能なコンテナなら
    // ALAC（デコード後サンプル完全保持。音源が可逆なら可逆変換、非可逆音源なら
    // 「非可逆音源からの再符号化」と明示し可逆変換とは表示しない）
    // ③WebM等ALAC不可ならOpus/AAC再エンコード（非可逆）
    let audios = p.audios();
    let alac_container = matches!(out.as_str(), "mp4" | "mov" | "mkv");
    plan.audio_actions = audios
        .iter()
        .map(|a| {
            if container_audio_codecs(&out).contains(&a.codec_name.as_str()) {
                AudioAction::Copy
            } else if alac_container {
                AudioAction::Alac
            } else if out == "webm" {
                AudioAction::Opus
            } else {
                AudioAction::Aac
            }
        })
        .collect();
    plan.audio_reencode = plan
        .audio_actions
        .iter()
        .any(|a| *a != AudioAction::Copy);
    plan.audio_lossless_encode = plan.audio_actions.contains(&AudioAction::Alac);
    plan.audio_alac_lossy_source = audios.iter().zip(plan.audio_actions.iter()).any(|(a, act)| {
        *act == AudioAction::Alac && classify_audio_codec(&a.codec_name) == AudioClass::Lossy
    });
    plan.audio_alac_unknown_source =
        audios.iter().zip(plan.audio_actions.iter()).any(|(a, act)| {
            *act == AudioAction::Alac && classify_audio_codec(&a.codec_name) == AudioClass::Unknown
        });
    if audios.is_empty() {
        dims.push(dim(crate::i18n::t("k0311"), crate::i18n::t("k0208"), crate::i18n::t("k0208"), crate::i18n::t("k0213")));
    } else {
        for (a, act) in audios.iter().zip(plan.audio_actions.iter()) {
            let class = classify_audio_codec(&a.codec_name);
            let before = format!(
                "{}（{}）{}ch {}Hz",
                a.codec_name,
                class.label(),
                a.channels.unwrap_or(0),
                a.sample_rate.unwrap_or(0)
            );
            let (after, status): (String, &str) = match act {
                AudioAction::Copy => (
                    crate::i18n::t("k0312").into(),
                    crate::i18n::t("k0213"),
                ),
                AudioAction::Alac => match class {
                    AudioClass::Lossless => (
                        crate::i18n::t("k0313")
                            .into(),
                        crate::i18n::t("k0213"),
                    ),
                    AudioClass::Lossy => (
                        crate::i18n::t("k0314")
                            .into(),
                        crate::i18n::t("k0197"),
                    ),
                    AudioClass::Unknown => (
                        crate::i18n::t("k0315")
                            .into(),
                        crate::i18n::t("k0197"),
                    ),
                },
                AudioAction::Opus => (
                    crate::i18n::t("k0316").into(),
                    crate::i18n::t("k0269"),
                ),
                AudioAction::Aac => (
                    crate::i18n::t("k0317").into(),
                    crate::i18n::t("k0269"),
                ),
            };
            dims.push(dim(crate::i18n::t("k0311"), before, after, status));
        }
        if plan
            .audio_actions
            .iter()
            .any(|a| matches!(a, AudioAction::Opus | AudioAction::Aac))
        {
            push_loss(&mut losses, "AUDIO-LOSS");
            push_loss(&mut losses, "LOSSY");
        }
    }

    // 字幕
    let subs = p.subtitles();
    let bitmap_sub = subs.iter().any(|s| {
        ["hdmv_pgs_subtitle", "dvd_subtitle", "dvb_subtitle", "xsub"].contains(&s.codec_name.as_str())
    });
    plan.subtitle = if subs.is_empty() {
        SubAction::None
    } else {
        match out.as_str() {
            "mkv" => SubAction::Copy,
            "mp4" | "mov" => {
                if bitmap_sub {
                    SubAction::Drop
                } else {
                    SubAction::MovText
                }
            }
            "webm" => {
                if bitmap_sub {
                    SubAction::Drop
                } else {
                    SubAction::WebVtt
                }
            }
            _ => SubAction::Drop,
        }
    };
    if !subs.is_empty() {
        let desc: Vec<String> = subs.iter().map(|s| s.codec_name.clone()).collect();
        match plan.subtitle {
            SubAction::Copy => dims.push(dim(
                crate::i18n::t("k0318"),
                desc.join(", "),
                crate::i18n::t("k0319"),
                crate::i18n::t("k0213"),
            )),
            SubAction::MovText => {
                push_loss(&mut losses, "METADATA-LOSS");
                dims.push(dim(
                    crate::i18n::t("k0318"),
                    desc.join(", "),
                    crate::i18n::t("k0320"),
                    crate::i18n::t("k0269"),
                ));
            }
            SubAction::WebVtt => {
                push_loss(&mut losses, "METADATA-LOSS");
                dims.push(dim(
                    crate::i18n::t("k0318"),
                    desc.join(", "),
                    crate::i18n::t("k0321"),
                    crate::i18n::t("k0269"),
                ));
            }
            SubAction::Drop => {
                push_loss(&mut losses, "METADATA-LOSS");
                dims.push(dim(
                    crate::i18n::t("k0318"),
                    desc.join(", "),
                    crate::i18n::t("k0322"),
                    crate::i18n::t("k0269"),
                ));
            }
            SubAction::None => {}
        }
    }

    // 添付・データ・チャプター
    let atts = p.attachments();
    plan.drop_attachments = !atts.is_empty() && out != "mkv";
    if !atts.is_empty() {
        if plan.drop_attachments {
            push_loss(&mut losses, "METADATA-LOSS");
            dims.push(dim(
                crate::i18n::t("k0323"),
                crate::i18n::tf("k0125", &[format!("{}", atts.len())]),
                crate::i18n::t("k0324"),
                crate::i18n::t("k0269"),
            ));
        } else {
            dims.push(dim(
                crate::i18n::t("k0323"),
                crate::i18n::tf("k0125", &[format!("{}", atts.len())]),
                crate::i18n::t("k0213"),
                crate::i18n::t("k0213"),
            ));
        }
    }
    if p.chapters > 0 {
        if out == "webm" {
            push_loss(&mut losses, "METADATA-LOSS");
            dims.push(dim(
                crate::i18n::t("k0325"),
                crate::i18n::tf("k0125", &[format!("{}", p.chapters)]),
                crate::i18n::t("k0326"),
                crate::i18n::t("k0269"),
            ));
        } else {
            dims.push(dim(
                crate::i18n::t("k0325"),
                crate::i18n::tf("k0125", &[format!("{}", p.chapters)]),
                crate::i18n::t("k0327"),
                crate::i18n::t("k0213"),
            ));
        }
    }
    let data_streams = p
        .streams
        .iter()
        .filter(|s| s.codec_type == "data")
        .count();
    plan.drop_data = data_streams > 0;
    if data_streams > 0 {
        push_loss(&mut losses, "METADATA-LOSS");
        dims.push(dim(
            crate::i18n::t("k0328"),
            crate::i18n::tf("k0125", &[format!("{}", data_streams)]),
            crate::i18n::t("k0329"),
            crate::i18n::t("k0269"),
        ));
    }
    dims.push(dim(
        crate::i18n::t("k0264"),
        crate::i18n::t("k0207"),
        crate::i18n::t("k0330"),
        crate::i18n::t("k0260"),
    ));
    // Remuxでもコンテナ固有情報は変わるため、純粋なREMUX表示は他損失がない場合のみ
    let pure_remux = plan.video_encode.is_none()
        && !plan.audio_reencode
        && matches!(plan.subtitle, SubAction::None | SubAction::Copy)
        && !plan.drop_attachments
        && losses.is_empty();
    if pure_remux {
        push_loss(&mut losses, "REMUX");
    } else if plan.video_encode.is_none() && !plan.audio_reencode {
        // ストリーム自体はコピーだが付随情報に損失あり
        push_loss(&mut losses, "REMUX");
    }

    let method = if plan.video_encode.is_none() && !plan.audio_reencode {
        crate::i18n::t("k0331").to_string()
    } else if let Some(enc) = &plan.video_encode {
        format!(
            "{}（{}）{}",
            if plan.video_lossless {
                crate::i18n::t("k0332")
            } else {
                crate::i18n::t("k0333")
            },
            enc,
            if plan.audio_alac_lossy_source || plan.audio_alac_unknown_source {
                crate::i18n::t("k0334")
            } else if plan.audio_lossless_encode {
                crate::i18n::t("k0335")
            } else if plan.audio_reencode {
                crate::i18n::t("k0336")
            } else {
                crate::i18n::t("k0337")
            }
        )
    } else if plan.audio_alac_lossy_source || plan.audio_alac_unknown_source {
        crate::i18n::t("k0338").to_string()
    } else if plan.audio_lossless_encode {
        crate::i18n::t("k0339").to_string()
    } else {
        crate::i18n::t("k0340").to_string()
    };
    plan.method = method.clone();
    let needs = needs_permission(&losses);
    let signature = format!(
        "video:{}->{}:{}:{}",
        v.codec_name,
        out,
        settings.video_codec.label(),
        losses.join(",")
    );
    Analysis {
        input: path.to_path_buf(),
        kind: MediaKind::Video,
        in_format: format!("{}/{}", p.format_name, v.codec_name),
        out_format: out.clone(),
        summary: format!(
            "{} {} {} -> {}（{}）",
            v.codec_name,
            format!("{}x{}", v.width.unwrap_or(0), v.height.unwrap_or(0)),
            v.fps().map(|f| format!("{f:.0}fps")).unwrap_or_default(),
            out.to_uppercase(),
            settings.video_codec.label()
        ),
        method,
        losses,
        dims,
        needs_permission: needs,
        unsupported: None,
        blocked: None,
        signature,
        plan,
        probe: Some(p),
    }
}

// ---------- 出力先解決・フォルダ走査 ----------
/// 複製モードのフォルダ名サフィックス。
/// 画像: 拡張子のみ（例 "jxl"）。動画: 拡張子＋明示コーデック名（例 "mp4 H.265"、
/// Losslessは "mp4 H.265 Lossless"）。コーデック自動時は拡張子のみ。
pub fn duplicate_suffix(kind: MediaKind, settings: &Settings) -> String {
    let ext = settings.out_format.to_lowercase();
    match kind {
        MediaKind::Image => ext,
        MediaKind::Video => match settings.video_codec.folder_label() {
            Some(c) => format!("{ext} {c}"),
            None => ext,
        },
    }
}

/// 複製モードの出力ルート = 元ルートの親 / "{ルート名} {サフィックス}"
pub fn duplicate_output_root(
    root: &Path,
    kind: MediaKind,
    settings: &Settings,
) -> Result<PathBuf, String> {
    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|n| !n.is_empty())
        .ok_or_else(|| {
            crate::i18n::tf("k0126", &[format!("{}", root.display())])
        })?;
    let parent = root.parent().ok_or_else(|| {
        crate::i18n::tf("k0127", &[format!("{}", root.display())])
    })?;
    Ok(parent.join(format!("{name} {}", duplicate_suffix(kind, settings))))
}

pub fn resolve_output(
    input: &Path,
    rel: Option<&Path>,
    settings: &Settings,
) -> Result<Option<PathBuf>, String> {
    // kind不明の旧経路: 拡張子から推定（複製モードのサフィックス判定用）
    let kind = if VIDEO_OUT_FORMATS.contains(&settings.out_format.to_lowercase().as_str()) {
        MediaKind::Video
    } else {
        MediaKind::Image
    };
    resolve_output_ex(input, rel, None, kind, settings)
}

/// 出力先解決（複製モード対応）。
/// - Specified: output_dir 配下（preserve_structureならrelの親を再現）
/// - SameFolder: 元ファイルのフォルダ（同上）
/// - DuplicateFolder: source_root（フォルダ追加時のルート）の隣に
///   「{ルート名} {拡張子}…」を作る。preserve_structureなら構造を再現し、
///   OFFなら複製先フォルダ直下へ平坦に出力する。
///   source_rootが無い単体ファイルは親フォルダをルートとみなす。
/// 既存の複製先フォルダがある場合はマージし、同名ファイルは衝突ポリシーに従う。
pub fn resolve_output_ex(
    input: &Path,
    rel: Option<&Path>,
    source_root: Option<&Path>,
    kind: MediaKind,
    settings: &Settings,
) -> Result<Option<PathBuf>, String> {
    let mode = if settings.output_mode == OutputMode::Specified && settings.same_folder {
        OutputMode::SameFolder // 旧設定互換
    } else {
        settings.output_mode
    };
    let (base, preserve) = match mode {
        OutputMode::SameFolder => (
            input
                .parent()
                .map(|p| p.to_path_buf())
                .ok_or(crate::i18n::t("k0341"))?,
            settings.preserve_structure,
        ),
        OutputMode::Specified => (
            settings
                .output_dir
                .clone()
                .ok_or(crate::i18n::t("k0342"))?,
            settings.preserve_structure,
        ),
        OutputMode::DuplicateFolder => {
            let root = match source_root {
                Some(r) => r.to_path_buf(),
                None => input
                    .parent()
                    .map(|p| p.to_path_buf())
                    .ok_or(crate::i18n::t("k0341"))?,
            };
            (duplicate_output_root(&root, kind, settings)?, settings.preserve_structure)
        }
    };
    let dir = if preserve {
        if let Some(r) = rel {
            if let Some(parent) = r.parent() {
                base.join(parent)
            } else {
                base.clone()
            }
        } else {
            base.clone()
        }
    } else {
        base.clone()
    };
    let stem = input
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "output".into());
    let ext = settings.out_format.to_lowercase();
    let candidate = dir.join(format!("{stem}.{ext}"));
    let same_as_input = paths_equal(&candidate, input);
    if same_as_input {
        // 元ファイルへの上書きは設定によらず禁止
        return match settings.collision {
            Collision::Skip => Ok(None),
            Collision::Rename => Ok(Some(unique_path(&dir, &stem, &ext))),
            Collision::Overwrite => Err(
                crate::i18n::t("k0343").into(),
            ),
        };
    }
    if candidate.exists() {
        match settings.collision {
            Collision::Skip => Ok(None),
            Collision::Rename => Ok(Some(unique_path(&dir, &stem, &ext))),
            Collision::Overwrite => Ok(Some(candidate)),
        }
    } else {
        Ok(Some(candidate))
    }
}

/// 変換対象外ファイルのコピー記録
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CopyRecord {
    pub input: String,
    pub output: String,
    pub size: u64,
    /// コピー後のSHA256が元と一致したか
    pub hash_match: bool,
    /// スキップ／失敗の理由（成功時は空）
    pub note: String,
}

/// 「変換対象外も完璧に再現」: 複製モードで、変換対象でないファイルを
/// 構造ごとそのままコピーし、空フォルダも再現する。
/// - 走査範囲はフォルダ追加時と同じ（recursive=falseならルート直下のみ）。
/// - converted_rel（変換ジョブになる相対パス）はコピーしない。
///   非対応・スキップ対象・その他ファイルはコピーする。
/// - .part（一時ファイル）とシンボリックリンクはコピーしない。
/// - 同名衝突は collision ポリシーに従う。元ファイル自体への上書きはしない。
/// - コピー後はSHA256でバイト一致を確認する。
pub fn replicate_non_targets(
    root: &Path,
    dup_root: &Path,
    recursive: bool,
    collision: Collision,
    converted_rel: &HashSet<PathBuf>,
    cancel: &AtomicBool,
) -> Vec<CopyRecord> {
    let mut records = Vec::new();
    // 複製先が元フォルダの中にある場合は再帰増殖を避けて何もしない
    if let (Ok(r), Ok(d)) = (std::fs::canonicalize(root), std::fs::canonicalize(dup_root)) {
        if d.starts_with(&r) {
            records.push(CopyRecord {
                input: root.to_string_lossy().into(),
                output: dup_root.to_string_lossy().into(),
                size: 0,
                hash_match: false,
                note: crate::i18n::t("k0344").into(),
            });
            return records;
        }
    }
    fn walk(
        dir: &Path,
        base: &Path,
        dup_root: &Path,
        recursive: bool,
        collision: Collision,
        converted_rel: &HashSet<PathBuf>,
        cancel: &AtomicBool,
        records: &mut Vec<CopyRecord>,
    ) {
        if cancel.load(Ordering::SeqCst) {
            return;
        }
        // 空フォルダも含め構造を再現する
        let rel_dir = dir.strip_prefix(base).unwrap_or(Path::new(""));
        let _ = std::fs::create_dir_all(dup_root.join(rel_dir));
        let entries = match std::fs::read_dir(dir) {
            Ok(e) => e,
            Err(_) => return,
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            if cancel.load(Ordering::SeqCst) {
                return;
            }
            let ft = match std::fs::symlink_metadata(&path) {
                Ok(m) => m.file_type(),
                Err(_) => continue,
            };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                if recursive {
                    walk(&path, base, dup_root, recursive, collision, converted_rel, cancel, records);
                }
                continue;
            }
            if !ft.is_file() {
                continue;
            }
            let ext = ext_lower(&path);
            if ext == "part" || path.to_string_lossy().contains(".part.") {
                continue;
            }
            let rel = match path.strip_prefix(base) {
                Ok(r) => r.to_path_buf(),
                Err(_) => continue,
            };
            if converted_rel.contains(&rel) {
                continue; // 変換ジョブ側で出力される
            }
            let dest = dup_root.join(&rel);
            if paths_equal(&dest, &path) {
                continue;
            }
            let dest = if dest.exists() {
                match collision {
                    Collision::Skip => {
                        records.push(CopyRecord {
                            input: path.to_string_lossy().into(),
                            output: dest.to_string_lossy().into(),
                            size: 0,
                            hash_match: false,
                            note: crate::i18n::t("k0345").into(),
                        });
                        continue;
                    }
                    Collision::Rename => {
                        let stem = dest
                            .file_stem()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_else(|| "file".into());
                        let dext = ext_lower(&dest);
                        let parent = dest.parent().map(|p| p.to_path_buf()).unwrap_or_default();
                        if dext.is_empty() {
                            unique_path(&parent, &stem, "")
                        } else {
                            unique_path(&parent, &stem, &dext)
                        }
                    }
                    Collision::Overwrite => dest,
                }
            } else {
                dest
            };
            if let Some(parent) = dest.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            match std::fs::copy(&path, &dest) {
                Ok(size) => {
                    let hash_match = match (sha256_file(&path), sha256_file(&dest)) {
                        (Ok(a), Ok(b)) => a == b,
                        _ => false,
                    };
                    records.push(CopyRecord {
                        input: path.to_string_lossy().into(),
                        output: dest.to_string_lossy().into(),
                        size,
                        hash_match,
                        note: if hash_match {
                            String::new()
                        } else {
                            crate::i18n::t("k0346").into()
                        },
                    });
                }
                Err(e) => records.push(CopyRecord {
                    input: path.to_string_lossy().into(),
                    output: dest.to_string_lossy().into(),
                    size: 0,
                    hash_match: false,
                    note: crate::i18n::tf("k0128", &[format!("{}", e)]),
                }),
            }
        }
    }
    walk(root, root, dup_root, recursive, collision, converted_rel, cancel, &mut records);
    records
}
fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    for i in 1..10000 {
        let p = if ext.is_empty() {
            dir.join(format!("{stem} ({i})"))
        } else {
            dir.join(format!("{stem} ({i}).{ext}"))
        };
        if !p.exists() {
            return p;
        }
    }
    if ext.is_empty() {
        dir.join(format!("{stem} (copy)"))
    } else {
        dir.join(format!("{stem} (copy).{ext}"))
    }
}
pub fn paths_equal(a: &Path, b: &Path) -> bool {
    let ca = std::fs::canonicalize(a).unwrap_or_else(|_| a.to_path_buf());
    let cb = std::fs::canonicalize(b).unwrap_or_else(|_| b.to_path_buf());
    if cfg!(windows) {
        ca.to_string_lossy().to_lowercase() == cb.to_string_lossy().to_lowercase()
    } else {
        ca == cb
    }
}

#[derive(Clone, Debug)]
pub struct ScanItem {
    pub path: PathBuf,
    pub rel: PathBuf,
    pub supported: bool,
    pub reason: String,
}
pub fn scan_folder(
    dir: &Path,
    kind: MediaKind,
    recursive: bool,
    exclude_dir: Option<&Path>,
) -> Vec<ScanItem> {
    let mut out = Vec::new();
    let exclude_canon = exclude_dir.and_then(|d| std::fs::canonicalize(d).ok());
    fn walk(
        dir: &Path,
        base: &Path,
        kind: MediaKind,
        recursive: bool,
        exclude: &Option<PathBuf>,
        out: &mut Vec<ScanItem>,
    ) {
        let entries = match std::fs::read_dir(dir) {
            Ok(e) => e,
            Err(_) => return,
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            let ft = match std::fs::symlink_metadata(&path) {
                Ok(m) => m.file_type(),
                Err(_) => continue,
            };
            if ft.is_symlink() {
                continue; // リンク先を辿らない（ループ回避）
            }
            if ft.is_dir() {
                if let Some(ex) = exclude {
                    if let Ok(c) = std::fs::canonicalize(&path) {
                        if c == *ex || c.starts_with(ex) {
                            continue;
                        }
                    }
                }
                if recursive {
                    walk(&path, base, kind, recursive, exclude, out);
                }
            } else if ft.is_file() {
                let ext = ext_lower(&path);
                if ext == "part" || path.to_string_lossy().contains(".part.") {
                    continue;
                }
                let rel = path
                    .strip_prefix(base)
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(|_| path.clone());
                if is_supported_input_ext(kind, &ext) {
                    out.push(ScanItem {
                        path,
                        rel,
                        supported: true,
                        reason: String::new(),
                    });
                } else if is_known_media_ext(&ext) {
                    let reason = separate_category_reason(&ext)
                        .map(|r| r.to_string())
                        .unwrap_or_else(|| {
                            crate::i18n::tf("k0113", &[format!("{}", ext), format!("{}", kind.label())])
                        });
                    out.push(ScanItem {
                        path,
                        rel,
                        supported: false,
                        reason,
                    });
                }
                // メディアでないファイルは黙って無視する
            }
        }
    }
    walk(dir, dir, kind, recursive, &exclude_canon, &mut out);
    out
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(format!("{:x}", h.finalize()))
}

// ---------- 変換 ----------
/// 検証内訳の1項目。「画素完全一致」のような一括判定ではなく、
/// 何を比較してどう判定したかを項目別に記録する。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VerifyDetail {
    /// 項目名（例: フレーム数・順序 / ピクセルフォーマット / 色範囲 / 音声サンプル）
    pub item: String,
    /// 入力側の値・状態
    pub input: String,
    /// 出力側の値・状態
    pub output: String,
    /// 一致 / 不一致 / 不明 / 未検証 / 表現変更（合成結果で判定）等
    pub verdict: String,
}
fn vdetail(item: &str, input: impl Into<String>, output: impl Into<String>, verdict: &str) -> VerifyDetail {
    VerifyDetail {
        item: item.into(),
        input: input.into(),
        output: output.into(),
        verdict: verdict.into(),
    }
}
/// 2つのタグ値の一致判定。どちらかが不明（unknown/unspecified/空）なら「不明」
fn tag_verdict(a: Option<&str>, b: Option<&str>) -> &'static str {
    let norm = |x: Option<&str>| -> Option<String> {
        let v = x?.trim().to_lowercase();
        if v.is_empty() || v == "unknown" || v == "unspecified" || v == "n/a" {
            None
        } else {
            Some(v)
        }
    };
    match (norm(a), norm(b)) {
        (Some(x), Some(y)) if x == y => crate::i18n::t("k0347"),
        (Some(_), Some(_)) => crate::i18n::t("k0348"),
        _ => crate::i18n::t("k0197"),
    }
}
fn tag_label(x: Option<&str>) -> String {
    match x {
        Some(v) if !v.trim().is_empty() => v.to_string(),
        _ => crate::i18n::t("k0197").into(),
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub input: String,
    pub output: String,
    pub in_format: String,
    pub out_format: String,
    pub method: String,
    pub predicted_losses: Vec<String>,
    pub detected_losses: Vec<String>,
    pub kept: Vec<String>,
    pub lost: Vec<String>,
    pub unverified: Vec<String>,
    pub in_size: u64,
    pub out_size: u64,
    #[serde(default)]
    pub size_delta: i64,
    #[serde(default)]
    pub size_delta_percent: f64,
    #[serde(default)]
    pub size_comparison: String,
    /// 画素一致（方法はkept/unverifiedに明記。元ファイル復元とは別項目）
    #[serde(default)]
    pub pixel_match: Option<bool>,
    /// 元JPEG完全復元（JPEG Recompression時のみ）
    #[serde(default)]
    pub original_restored: Option<bool>,
    /// 検証内訳（項目別の入力/出力/判定。画素・音声・字幕・メタデータは別項目）
    #[serde(default)]
    pub verification_details: Vec<VerifyDetail>,
    pub result: String,
    pub engine_version: String,
    pub error: Option<String>,
}

pub fn format_bytes(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// 変換前後のサイズ比較。増加も正常な結果として表示する（エラーにしない）。
pub fn size_comparison(in_size: u64, out_size: u64) -> (i64, f64, String) {
    let delta = out_size as i64 - in_size as i64;
    let percent = if in_size > 0 {
        delta as f64 / in_size as f64 * 100.0
    } else {
        0.0
    };
    let sign = if delta > 0 { "+" } else if delta < 0 { "-" } else { "" };
    let note = if delta > 0 {
        crate::i18n::t("k0349")
    } else {
        ""
    };
    (
        delta,
        percent,
        format!(
            "{} → {} bytes（{sign}{} bytes / {sign}{:.1}%）{note}",
            format_bytes(in_size),
            format_bytes(out_size),
            format_bytes(delta.unsigned_abs()),
            percent.abs(),
        ),
    )
}

fn ffmpeg_image_args(
    input: &Path,
    part: &Path,
    settings: &Settings,
    analysis: &Analysis,
) -> Vec<String> {
    let out = settings.out_format.to_lowercase();
    let v = analysis.probe.as_ref().and_then(|p| p.video()).cloned();
    let alpha = v.as_ref().map(|s| s.has_alpha()).unwrap_or(false);
    let depth = v.as_ref().map(|s| s.bit_depth()).unwrap_or(8);
    let frames = v.as_ref().and_then(|s| s.nb_frames).unwrap_or(1);
    let animated = frames > 1;
    let mut a: Vec<String> = vec![
        "-nostdin".into(),
        "-hide_banner".into(),
        "-protocol_whitelist".into(),
        "file,pipe".into(),
        "-i".into(),
        input.to_string_lossy().into(),
        "-map_metadata".into(),
        "0".into(),
    ];
    match out.as_str() {
        "jpg" => {
            if alpha {
                let bg = if settings.bg_white { "white" } else { "black" };
                a.extend([
                    "-filter_complex".into(),
                    format!("[0:v]split[a][b];[a]format=rgb24,drawbox=color={bg}:t=fill[bg];[bg][b]overlay=format=auto,format=yuvj420p[out]"),
                    "-map".into(),
                    "[out]".into(),
                ]);
            } else {
                a.extend(["-pix_fmt".into(), "yuvj420p".into()]);
            }
            // ffmpegの-q:vは2(高品質)〜31。品質95→約2、品質50→約12に写像
            let q = ((100u16 - settings.jpg_quality as u16) * 29 / 100 + 2).clamp(2, 31);
            a.extend([
                "-c:v".into(),
                "mjpeg".into(),
                "-q:v".into(),
                q.to_string(),
                "-frames:v".into(),
                "1".into(),
                "-f".into(),
                "image2".into(),
            ]);
        }
        "png" => {
            let pf = if depth > 8 {
                if alpha { "rgba64be" } else { "rgb48be" }
            } else if alpha {
                "rgba"
            } else {
                "rgb24"
            };
            a.extend([
                "-c:v".into(),
                "png".into(),
                "-pix_fmt".into(),
                pf.into(),
                "-frames:v".into(),
                "1".into(),
                "-f".into(),
                "image2".into(),
            ]);
        }
        "webp" => {
            if animated {
                a.extend([
                    "-c:v".into(),
                    "libwebp_anim".into(),
                    "-lossless".into(),
                    "1".into(),
                    "-loop".into(),
                    "0".into(),
                    "-f".into(),
                    "webp".into(),
                ]);
            } else {
                a.extend([
                    "-c:v".into(),
                    "libwebp".into(),
                    "-lossless".into(),
                    "1".into(),
                    "-frames:v".into(),
                    "1".into(),
                    "-f".into(),
                    "webp".into(),
                ]);
            }
        }
        "gif" => {
            a.extend([
                "-filter_complex".into(),
                "[0:v]split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=bayer[out]"
                    .into(),
                "-map".into(),
                "[out]".into(),
                "-loop".into(),
                "0".into(),
                "-f".into(),
                "gif".into(),
            ]);
        }
        "bmp" => {
            a.extend([
                "-c:v".into(),
                "bmp".into(),
                "-pix_fmt".into(),
                if alpha { "bgra".into() } else { "bgr24".into() },
                "-frames:v".into(),
                "1".into(),
                "-f".into(),
                "image2".into(),
            ]);
        }
        "tiff" => {
            let pf = if depth > 8 {
                if alpha { "rgba64le" } else { "rgb48le" }
            } else if alpha {
                "rgba"
            } else {
                "rgb24"
            };
            a.extend([
                "-c:v".into(),
                "tiff".into(),
                "-pix_fmt".into(),
                pf.into(),
                "-frames:v".into(),
                "1".into(),
                "-f".into(),
                "image2".into(),
            ]);
        }
        "avif" => {
            a.extend([
                "-c:v".into(),
                "libaom-av1".into(),
                "-still-picture".into(),
                "1".into(),
                "-crf".into(),
                "12".into(),
                "-b:v".into(),
                "0".into(),
                "-cpu-used".into(),
                "4".into(),
                "-pix_fmt".into(),
                "yuv444p10le".into(),
                "-frames:v".into(),
                "1".into(),
                "-f".into(),
                "avif".into(),
            ]);
        }
        "jxl" => {
            a.extend([
                "-c:v".into(),
                "libjxl".into(),
                "-distance".into(),
                "0".into(),
                "-frames:v".into(),
                "1".into(),
                "-f".into(),
                "image2".into(),
            ]);
        }
        _ => {}
    }
    a.push(part.to_string_lossy().into());
    a
}

fn ffmpeg_video_args(
    input: &Path,
    part: &Path,
    settings: &Settings,
    analysis: &Analysis,
) -> Vec<String> {
    let out = settings.out_format.to_lowercase();
    let p = analysis.probe.clone().unwrap_or_default();
    let plan = &analysis.plan;
    let mut a: Vec<String> = vec![
        "-nostdin".into(),
        "-hide_banner".into(),
        "-protocol_whitelist".into(),
        "file,pipe".into(),
        "-i".into(),
        input.to_string_lossy().into(),
    ];
    // マップ（ストリーム単位）
    for s in &p.streams {
        match s.codec_type.as_str() {
            "video" => {
                // 添付画像（カバーアート）は映像として扱わない: 最初の映像のみ
                if p.video().map(|v| v.index) == Some(s.index) {
                    a.extend(["-map".into(), format!("0:{}", s.index)]);
                }
            }
            "audio" => a.extend(["-map".into(), format!("0:{}", s.index)]),
            "subtitle" => {
                if plan.subtitle != SubAction::Drop {
                    a.extend(["-map".into(), format!("0:{}", s.index)]);
                }
            }
            "attachment" => {
                if !plan.drop_attachments {
                    a.extend(["-map".into(), format!("0:{}", s.index)]);
                }
            }
            _ => {} // dataストリームは落とす（分析で付随情報として扱う）
        }
    }
    // 映像
    match &plan.video_encode {
        None => a.extend(["-c:v".into(), "copy".into()]),
        Some(codec) => {
            let v = p.video().cloned().unwrap_or_default();
            let depth = v.bit_depth();
            let lossless = plan.video_lossless;
            match codec.as_str() {
                "h264" => {
                    a.extend(["-c:v".into(), "libx264".into()]);
                    if lossless {
                        // H.264 Lossless: qp0
                        a.extend(["-qp".into(), "0".into()]);
                    } else {
                        a.extend(["-crf".into(), settings.crf_h264.to_string()]);
                    }
                    a.extend([
                        "-preset".into(),
                        "medium".into(),
                        "-pix_fmt".into(),
                        "yuv420p".into(),
                    ]);
                }
                "hevc" => {
                    a.extend(["-c:v".into(), "libx265".into()]);
                    if lossless {
                        // HEVC Lossless: x265 lossless=1（CRFは適用しない）
                        a.extend(["-x265-params".into(), "lossless=1".into()]);
                    } else {
                        a.extend(["-crf".into(), settings.crf_h265.to_string()]);
                    }
                    a.extend([
                        "-preset".into(),
                        "medium".into(),
                        "-pix_fmt".into(),
                        if depth > 8 {
                            "yuv420p10le".into()
                        } else {
                            "yuv420p".into()
                        },
                    ]);
                    if out == "mp4" || out == "mov" {
                        a.extend(["-tag:v".into(), "hvc1".into()]);
                    }
                }
                _ => {
                    // av1: SVT-AV1（速度と品質のバランス）
                    a.extend(["-c:v".into(), "libsvtav1".into()]);
                    if lossless {
                        // AV1 Lossless: SVT-AV1 lossless=1（実機で画素完全一致を実測済み）
                        a.extend(["-svtav1-params".into(), "lossless=1".into()]);
                    } else {
                        a.extend(["-crf".into(), settings.crf_av1.to_string()]);
                    }
                    a.extend([
                        "-preset".into(),
                        "6".into(),
                        "-pix_fmt".into(),
                        if depth > 8 {
                            "yuv420p10le".into()
                        } else {
                            "yuv420p".into()
                        },
                    ]);
                }
            }
        }
    }
    // 音声（トラック単位: コピー優先、格納不可はALAC、WebMはOpus）
    for (i, act) in plan.audio_actions.iter().enumerate() {
        match act {
            AudioAction::Copy => a.extend([format!("-c:a:{i}"), "copy".into()]),
            AudioAction::Alac => a.extend([format!("-c:a:{i}"), "alac".into()]),
            AudioAction::Opus => a.extend([
                format!("-c:a:{i}"),
                "libopus".into(),
                format!("-b:a:{i}"),
                "256k".into(),
            ]),
            AudioAction::Aac => a.extend([
                format!("-c:a:{i}"),
                "aac".into(),
                format!("-b:a:{i}"),
                "320k".into(),
            ]),
        }
    }
    // 字幕
    if !p.subtitles().is_empty() && plan.subtitle != SubAction::Drop {
        let sc = match plan.subtitle {
            SubAction::Copy => "copy",
            SubAction::MovText => "mov_text",
            SubAction::WebVtt => "webvtt",
            _ => "copy",
        };
        a.extend(["-c:s".into(), sc.into()]);
    }
    if !p.attachments().is_empty() && !plan.drop_attachments {
        a.extend(["-c:t".into(), "copy".into()]);
    }
    a.extend(["-map_metadata".into(), "0".into()]);
    if out != "webm" {
        a.extend(["-map_chapters".into(), "0".into()]);
    } else {
        a.extend(["-map_chapters".into(), "-1".into()]);
    }
    if out == "mp4" || out == "mov" {
        a.extend(["-movflags".into(), "+faststart".into()]);
        a.extend(["-avoid_negative_ts".into(), "make_zero".into()]);
    }
    let muxer = match out.as_str() {
        "mkv" => "matroska",
        other => other,
    };
    a.extend(["-f".into(), muxer.into()]);
    a.push(part.to_string_lossy().into());
    a
}

pub struct RunResult {
    pub success: bool,
    pub cancelled: bool,
    pub stderr_tail: String,
}

pub fn run_ffmpeg(
    engine: &Engine,
    args: &[String],
    duration_sec: Option<f64>,
    cancel: &Arc<AtomicBool>,
    progress: &dyn Fn(f32, String),
) -> RunResult {
    let mut full: Vec<String> = vec!["-progress".into(), "pipe:1".into(), "-nostats".into()];
    full.extend(args.iter().cloned());
    let mut child: Child = match base_command(&engine.ffmpeg)
        .args(&full)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            return RunResult {
                success: false,
                cancelled: false,
                stderr_tail: crate::i18n::tf("k0129", &[format!("{}", e)]),
            }
        }
    };
    // stderr を別スレッドで吸い上げる（パイプ詰まり防止）
    let stderr_thread = child.stderr.take().map(|se| {
        std::thread::spawn(move || {
            let reader = BufReader::new(se);
            let mut lines: Vec<String> = Vec::new();
            for line in reader.lines() {
                if let Ok(l) = line {
                    lines.push(l);
                    if lines.len() > 60 {
                        lines.remove(0);
                    }
                }
            }
            lines.join("\n")
        })
    });
    if let Some(so) = child.stdout.take() {
        let reader = BufReader::new(so);
        for line in reader.lines() {
            if cancel.load(Ordering::SeqCst) {
                let _ = child.kill();
                break;
            }
            if let Ok(l) = line {
                if let Some(v) = l.strip_prefix("out_time_ms=") {
                    if let (Ok(us), Some(dur)) = (v.trim().parse::<f64>(), duration_sec) {
                        if dur > 0.0 {
                            let frac = ((us / 1_000_000.0) / dur).clamp(0.0, 1.0) as f32;
                            progress(frac, crate::i18n::tf("k0130", &[format!("{:.0}", frac * 100.0)]));
                        }
                    }
                }
            }
        }
    }
    // stdoutが閉じてもキャンセル監視を続ける
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) => {
                if cancel.load(Ordering::SeqCst) {
                    let _ = child.kill();
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(_) => break None,
        }
    };
    let stderr_tail = stderr_thread
        .and_then(|t| t.join().ok())
        .unwrap_or_default();
    RunResult {
        success: status.map(|s| s.success()).unwrap_or(false),
        cancelled: cancel.load(Ordering::SeqCst),
        stderr_tail,
    }
}

// ---------- 検証 ----------
fn decode_first_frame_raw(engine: &Engine, path: &Path, depth: u32) -> Option<Vec<u8>> {
    let pix = if depth > 8 { "rgba64le" } else { "rgba" };
    let out = base_command(&engine.ffmpeg)
        .args([
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "file,pipe",
            "-i",
            &path.to_string_lossy(),
            "-frames:v",
            "1",
            "-f",
            "rawvideo",
            "-pix_fmt",
            pix,
            "-",
        ])
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }
    Some(out.stdout)
}

fn decode_first_frame_hash(engine: &Engine, path: &Path, depth: u32) -> Option<String> {
    let raw = decode_first_frame_raw(engine, path, depth)?;
    let mut h = Sha256::new();
    h.update(&raw);
    Some(format!("{:x}", h.finalize()))
}

/// framemd5のフレーム別ハッシュ列を取得する。
/// framemd5は、デコード後の各フレームのプレーンデータ（ピクセルフォーマットに
/// 依存する生の平面データ。色空間タグやメタデータは含まない）をMD5したもの。
/// したがって「framemd5列の一致」は、フレーム数・順序・各フレームの
/// デコード後プレーンデータの一致を意味し、色空間タグ・音声・字幕・
/// メタデータの保持は別途判定が必要。
fn framemd5_frames(engine: &Engine, path: &Path, stream_index: usize) -> Option<Vec<String>> {
    let out = base_command(&engine.ffmpeg)
        .args([
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "file,pipe",
            "-i",
            &path.to_string_lossy(),
            "-map",
            &format!("0:{stream_index}"),
            "-fps_mode",
            "passthrough",
            "-f",
            "framemd5",
            "-",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut frames = Vec::new();
    for line in text.lines() {
        if line.starts_with('#') {
            continue;
        }
        if let Some(hash) = line.rsplit(',').next() {
            frames.push(hash.trim().to_string());
        }
    }
    if frames.is_empty() {
        None
    } else {
        Some(frames)
    }
}

/// 音声サンプルの一致検証用に、デコード後サンプルを共通形式（s32le）で
/// ハッシュする。framemd5はコーデックごとのフレーム分割（例: FLAC 4608
/// サンプル/フレーム、ALAC 4096サンプル/フレーム）でハッシュ列が変わるため
/// 音声には使わず、全サンプル列そのものを比較する。
/// 戻り値: (SHA256, サンプル数)。チャンネル数・サンプリングレートは入力に揃える。
fn audio_sample_hash(
    engine: &Engine,
    path: &Path,
    stream_index: usize,
    channels: u32,
    sample_rate: u32,
) -> Option<(String, u64)> {
    let out = base_command(&engine.ffmpeg)
        .args([
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "file,pipe",
            "-i",
            &path.to_string_lossy(),
            "-map",
            &format!("0:{stream_index}"),
            "-ac",
            &channels.to_string(),
            "-ar",
            &sample_rate.to_string(),
            "-f",
            "s32le",
            "-",
        ])
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }
    let mut h = Sha256::new();
    h.update(&out.stdout);
    let samples = (out.stdout.len() / 4) as u64 / channels.max(1) as u64;
    Some((format!("{:x}", h.finalize()), samples))
}

/// APNGのacTL/fcTL情報（ループ回数・フレーム表示時間・dispose/blend）
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ApngInfo {
    pub num_frames: u32,
    /// 0 = 無限ループ
    pub num_plays: u32,
    /// 各フレームの表示時間（ミリ秒）
    pub durations_ms: Vec<f64>,
    pub dispose_ops: Vec<u8>,
    pub blend_ops: Vec<u8>,
}
pub fn parse_apng(data: &[u8]) -> Option<ApngInfo> {
    if data.len() < 8 || &data[0..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let mut info = ApngInfo::default();
    let mut found_actl = false;
    let mut pos = 8usize;
    while pos + 8 <= data.len() {
        let size = u32::from_be_bytes(data[pos..pos + 4].try_into().ok()?) as usize;
        let tag = &data[pos + 4..pos + 8];
        let payload = data.get(pos + 8..pos + 8 + size)?;
        match tag {
            b"acTL" if size >= 8 => {
                info.num_frames = u32::from_be_bytes(payload[0..4].try_into().ok()?);
                info.num_plays = u32::from_be_bytes(payload[4..8].try_into().ok()?);
                found_actl = true;
            }
            b"fcTL" if size >= 26 => {
                let delay_num = u16::from_be_bytes(payload[20..22].try_into().ok()?) as f64;
                let delay_den = u16::from_be_bytes(payload[22..24].try_into().ok()?) as f64;
                // APNG仕様: delay_den=0 は 100 として扱う
                let den = if delay_den == 0.0 { 100.0 } else { delay_den };
                info.durations_ms.push(delay_num / den * 1000.0);
                info.dispose_ops.push(payload[24]);
                info.blend_ops.push(payload[25]);
            }
            _ => {}
        }
        pos += 12 + size;
    }
    if found_actl {
        Some(info)
    } else {
        None
    }
}

/// jxlinfo出力からフレーム表示時間（ms）の列を取り出す（Layer行は除く）
pub fn parse_jxlinfo_durations(text: &str) -> Vec<f64> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if !line.starts_with("Frame:") {
            continue;
        }
        if let Some(idx) = line.rfind("duration:") {
            let rest = line[idx + "duration:".len()..].trim();
            if let Some(num) = rest.strip_suffix("ms") {
                if let Ok(v) = num.trim().parse::<f64>() {
                    out.push(v);
                }
            }
        }
    }
    out
}

fn jxlinfo_frame_count(engine: &Engine, path: &Path) -> Option<usize> {
    let info = engine.jxlinfo.as_ref()?;
    let out = run_capture_combined(info, &[&path.to_string_lossy()]).ok()?;
    let n = out.lines().filter(|l| l.starts_with("Frame:")).count();
    if n > 0 {
        Some(n)
    } else if out.contains("JPEG XL image") || out.contains("JPEG XL animation") {
        Some(1)
    } else {
        None
    }
}

fn stream_hash(engine: &Engine, path: &Path, stream_index: usize) -> Option<String> {
    let out = base_command(&engine.ffmpeg)
        .args([
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "file,pipe",
            "-i",
            &path.to_string_lossy(),
            "-map",
            &format!("0:{stream_index}"),
            "-c",
            "copy",
            "-f",
            "streamhash",
            "-hash",
            "sha256",
            "-",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        if line.starts_with(|c: char| c.is_ascii_digit()) {
            if let Some(hash) = line.rsplit(',').next() {
                return Some(hash.trim().to_string());
            }
        }
    }
    None
}

struct VerifyOutcome {
    result: String,
    kept: Vec<String>,
    lost: Vec<String>,
    unverified: Vec<String>,
    detected: Vec<String>,
    pixel_match: Option<bool>,
    original_restored: Option<bool>,
    details: Vec<VerifyDetail>,
}
impl VerifyOutcome {
    fn new(result: &str) -> Self {
        VerifyOutcome {
            result: result.into(),
            kept: vec![],
            lost: vec![],
            unverified: vec![],
            detected: vec![],
            pixel_match: None,
            original_restored: None,
            details: vec![],
        }
    }
}

/// アニメーション全フレームを合成済みRGBAでデコードする（上限256MB）
fn decode_animation_rgba(engine: &Engine, path: &Path) -> Option<Vec<u8>> {
    let out = base_command(&engine.ffmpeg)
        .args([
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "file,pipe",
            "-i",
            &path.to_string_lossy(),
            "-vf",
            "format=rgba",
            "-fps_mode",
            "passthrough",
            "-f",
            "rawvideo",
            "-",
        ])
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.is_empty() || out.stdout.len() > 256 * 1024 * 1024 {
        return None;
    }
    Some(out.stdout)
}

fn verify_image_special(
    engine: &Engine,
    input: &Path,
    output: &Path,
    analysis: &Analysis,
) -> Option<VerifyOutcome> {
    let plan = &analysis.plan;
    if plan.copy_file {
        let mut o = VerifyOutcome::new("VERIFIED LOSSLESS");
        match (sha256_file(input), sha256_file(output)) {
            (Ok(a), Ok(b)) if a == b => {
                o.kept.push(crate::i18n::t("k0350").into());
                o.pixel_match = Some(true);
            }
            (Ok(_), Ok(_)) => {
                o.result = "VERIFICATION FAILED".into();
                o.lost.push(crate::i18n::t("k0351").into());
                o.pixel_match = Some(false);
            }
            _ => {
                o.result = "PARTIALLY VERIFIED".into();
                o.unverified.push(crate::i18n::t("k0352").into());
            }
        }
        return Some(o);
    }
    if plan.jpeg_recompression {
        // 画素一致と元JPEG完全復元は別項目として検証する（混同しない）
        let mut o = VerifyOutcome::new("PARTIALLY VERIFIED");
        let in_p = analysis.probe.clone().unwrap_or_default();
        let in_v = in_p.video().cloned().unwrap_or_default();
        if let Ok(out_p) = probe(engine, output, true) {
            let out_v = out_p.video().cloned().unwrap_or_default();
            if in_v.width == out_v.width && in_v.height == out_v.height {
                o.kept.push(crate::i18n::tf("k0131", &[format!("{}", in_v.width.unwrap_or(0)), format!("{}", in_v.height.unwrap_or(0))]));
            } else {
                o.lost.push(crate::i18n::t("k0353").into());
            }
        }
        match &engine.djxl {
            Some(djxl) => {
                // 出力と同じフォルダに一時復元して比較し、必ず削除する
                let recon = output.with_file_name(format!(
                    ".recon-{}.jpg",
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_nanos())
                        .unwrap_or(0)
                ));
                let run = run_capture_combined(
                    djxl,
                    &[&output.to_string_lossy(), &recon.to_string_lossy()],
                );
                match run {
                    Ok(text) if recon.is_file() => {
                        let reconstructed = text.contains("Reconstructed to JPEG");
                        // (b) 元JPEG完全復元（バイト一致）
                        match (sha256_file(input), sha256_file(&recon)) {
                            (Ok(a), Ok(b)) if a == b => {
                                o.original_restored = Some(true);
                                o.kept.push(
                                    crate::i18n::t("k0354")
                                        .into(),
                                );
                            }
                            (Ok(_), Ok(_)) => {
                                o.original_restored = Some(false);
                                o.lost.push(crate::i18n::tf("k0132", &[format!("{}", if reconstructed {
                                        "Reconstructed to JPEG"
                                    } else {
                                        crate::i18n::t("k0432")
                                    })]));
                            }
                            _ => {
                                o.unverified.push(crate::i18n::t("k0355").into());
                            }
                        }
                        // (a) 画素一致（元JPEGと復元JPEGを同一デコーダで比較）
                        let h_in = decode_first_frame_hash(engine, input, 8);
                        let h_recon = decode_first_frame_hash(engine, &recon, 8);
                        o.pixel_match = match (h_in, h_recon) {
                            (Some(a), Some(b)) => Some(a == b),
                            _ => None,
                        };
                        match o.pixel_match {
                            Some(true) => o.kept.push(
                                crate::i18n::t("k0356")
                                    .into(),
                            ),
                            Some(false) => {
                                o.lost.push(crate::i18n::t("k0357").into())
                            }
                            None => o.unverified.push(crate::i18n::t("k0358").into()),
                        }
                        // 直接JXLデコードとの色変換丸め差は別途正直に記録する
                        if let (Some(raw_in), Some(raw_out)) = (
                            decode_first_frame_raw(engine, input, 8),
                            decode_first_frame_raw(engine, output, 8),
                        ) {
                            if raw_in.len() == raw_out.len() && raw_in != raw_out {
                                let max_diff = raw_in
                                    .iter()
                                    .zip(raw_out.iter())
                                    .map(|(a, b)| a.abs_diff(*b))
                                    .max()
                                    .unwrap_or(0);
                                o.unverified.push(crate::i18n::tf("k0133", &[format!("{}", max_diff)]));
                            }
                        }
                    }
                    Ok(_) => {
                        o.unverified
                            .push(crate::i18n::t("k0359").into());
                    }
                    Err(e) => {
                        o.unverified.push(crate::i18n::tf("k0134", &[format!("{}", e)]));
                    }
                }
                let _ = std::fs::remove_file(&recon);
            }
            None => {
                o.unverified
                    .push(crate::i18n::t("k0360").into());
                o.unverified.push(crate::i18n::t("k0361").into());
            }
        }
        o.result = if o.original_restored == Some(true) && o.pixel_match == Some(true) {
            "VERIFIED LOSSLESS".into()
        } else if o.pixel_match == Some(false) {
            "VERIFICATION FAILED".into()
        } else if o.pixel_match == Some(true) {
            "VERIFIED PIXEL MATCH".into()
        } else {
            "PARTIALLY VERIFIED".into()
        };
        return Some(o);
    }
    if plan.jxl_restore_jpeg {
        let mut o = VerifyOutcome::new("PARTIALLY VERIFIED");
        match probe(engine, output, true) {
            Ok(p) => {
                let v = p.video().cloned().unwrap_or_default();
                if v.codec_name == "mjpeg" {
                    o.kept.push(
                        crate::i18n::t("k0362")
                            .into(),
                    );
                    o.kept.push(crate::i18n::tf("k0131", &[format!("{}", v.width.unwrap_or(0)), format!("{}", v.height.unwrap_or(0))]));
                } else {
                    o.result = "VERIFICATION FAILED".into();
                    o.lost.push(crate::i18n::tf("k0135", &[format!("{}", v.codec_name)]));
                }
            }
            Err(e) => {
                o.result = "VERIFICATION FAILED".into();
                o.unverified.push(crate::i18n::tf("k0136", &[format!("{}", e)]));
            }
        }
        o.unverified.push(
            crate::i18n::t("k0363")
                .into(),
        );
        return Some(o);
    }
    if plan.cjxl_lossless {
        // GIF/APNGアニメーション→JXL: 項目別に実測する。
        // 手段: jxlinfo（フレーム数・表示時間）、djxlでAPNGへ復元して
        // acTL/fcTL（ループ・表示時間・dispose/blend）と全フレーム画素を比較。
        // 読めない項目は合格扱いにせず未検証として記録する。
        let mut o = VerifyOutcome::new("PARTIALLY VERIFIED");
        let in_frames = analysis
            .probe
            .as_ref()
            .and_then(|p| p.video())
            .and_then(|v| v.nb_frames)
            .unwrap_or(1);
        let in_data = std::fs::read(input).unwrap_or_default();
        let in_apng = parse_apng(&in_data);
        // jxlinfo
        let jxl_text = engine
            .jxlinfo
            .as_ref()
            .and_then(|info| run_capture_combined(info, &[&output.to_string_lossy()]).ok());
        let out_durations = jxl_text
            .as_deref()
            .map(parse_jxlinfo_durations)
            .unwrap_or_default();
        match jxlinfo_frame_count(engine, output) {
            Some(n) if n as u64 == in_frames => {
                o.kept.push(crate::i18n::tf("k0137", &[format!("{}", in_frames)]));
                o.details.push(vdetail(
                    crate::i18n::t("k0364"),
                    crate::i18n::tf("k0114", &[format!("{}", in_frames)]),
                    crate::i18n::tf("k0114", &[format!("{}", n)]),
                    crate::i18n::t("k0347"),
                ));
            }
            Some(n) => {
                o.lost.push(crate::i18n::tf("k0138", &[format!("{}", in_frames), format!("{}", n)]));
                o.detected.push("FRAME-LOSS".into());
                o.details.push(vdetail(
                    crate::i18n::t("k0364"),
                    crate::i18n::tf("k0114", &[format!("{}", in_frames)]),
                    crate::i18n::tf("k0114", &[format!("{}", n)]),
                    crate::i18n::t("k0348"),
                ));
            }
            None => {
                o.unverified.push(crate::i18n::t("k0365").into());
                o.details.push(vdetail(
                    crate::i18n::t("k0364"),
                    crate::i18n::tf("k0114", &[format!("{}", in_frames)]),
                    crate::i18n::t("k0366"),
                    crate::i18n::t("k0367"),
                ));
            }
        }
        // 表示時間
        if let Some(ap) = &in_apng {
            let fmt_durs = |ds: &[f64]| {
                ds.iter()
                    .map(|d| format!("{d:.0}ms"))
                    .collect::<Vec<_>>()
                    .join("/")
            };
            if out_durations.len() == ap.durations_ms.len()
                && out_durations
                    .iter()
                    .zip(ap.durations_ms.iter())
                    .all(|(a, b)| (a - b).abs() < 0.6)
            {
                o.kept.push(crate::i18n::tf("k0139", &[format!("{}", fmt_durs(&ap.durations_ms))]));
                o.details.push(vdetail(
                    crate::i18n::t("k0256"),
                    fmt_durs(&ap.durations_ms),
                    fmt_durs(&out_durations),
                    crate::i18n::t("k0347"),
                ));
            } else if out_durations.is_empty() {
                o.unverified.push(crate::i18n::t("k0368").into());
                o.details.push(vdetail(
                    crate::i18n::t("k0256"),
                    fmt_durs(&ap.durations_ms),
                    crate::i18n::t("k0366"),
                    crate::i18n::t("k0367"),
                ));
            } else {
                o.lost.push(crate::i18n::tf("k0140", &[format!("{}", fmt_durs(&ap.durations_ms)), format!("{}", fmt_durs(&out_durations))]));
                o.details.push(vdetail(
                    crate::i18n::t("k0256"),
                    fmt_durs(&ap.durations_ms),
                    fmt_durs(&out_durations),
                    crate::i18n::t("k0348"),
                ));
            }
        }
        // djxlでAPNGへ復元してループ・ブレンド・画素を比較
        let mut roundtrip_done = false;
        if let Some(djxl) = &engine.djxl {
            let recon = output.with_file_name(format!(
                ".recon-anim-{}.apng",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            ));
            let run = run_capture_combined(
                djxl,
                &[&output.to_string_lossy(), &recon.to_string_lossy()],
            );
            if run.is_ok() && recon.is_file() {
                roundtrip_done = true;
                let recon_data = std::fs::read(&recon).unwrap_or_default();
                let out_apng = parse_apng(&recon_data);
                if let (Some(ap), Some(op)) = (&in_apng, &out_apng) {
                    let loop_label = |n: u32| {
                        if n == 0 {
                            crate::i18n::t("k0369").to_string()
                        } else {
                            crate::i18n::tf("k0141", &[format!("{}", n)])
                        }
                    };
                    if ap.num_plays == op.num_plays {
                        o.kept.push(crate::i18n::tf("k0142", &[format!("{}", loop_label(ap.num_plays))]));
                        o.details.push(vdetail(
                            crate::i18n::t("k0258"),
                            loop_label(ap.num_plays),
                            loop_label(op.num_plays),
                            crate::i18n::t("k0347"),
                        ));
                    } else {
                        o.lost.push(crate::i18n::tf("k0143", &[format!("{}", loop_label(ap.num_plays)), format!("{}", loop_label(op.num_plays))]));
                        o.detected.push("METADATA-LOSS".into());
                        o.details.push(vdetail(
                            crate::i18n::t("k0258"),
                            loop_label(ap.num_plays),
                            crate::i18n::tf("k0144", &[format!("{}", loop_label(op.num_plays))]),
                            crate::i18n::t("k0348"),
                        ));
                    }
                    // ブレンド/破棄処理の表現
                    let ops_label = |d: &[u8], b: &[u8]| {
                        format!(
                            "dispose={:?} blend={:?}",
                            d, b
                        )
                    };
                    if ap.dispose_ops == op.dispose_ops && ap.blend_ops == op.blend_ops {
                        o.details.push(vdetail(
                            crate::i18n::t("k0370"),
                            ops_label(&ap.dispose_ops, &ap.blend_ops),
                            ops_label(&op.dispose_ops, &op.blend_ops),
                            crate::i18n::t("k0347"),
                        ));
                    } else {
                        o.details.push(vdetail(
                            crate::i18n::t("k0370"),
                            ops_label(&ap.dispose_ops, &ap.blend_ops),
                            crate::i18n::tf("k0145", &[format!("{}", ops_label(&op.dispose_ops, &op.blend_ops))]),
                            crate::i18n::t("k0371"),
                        ));
                    }
                }
                // 全フレーム画素比較（合成済みRGBA、fps_mode passthroughでフレーム列を保つ）
                let raw_in = decode_animation_rgba(engine, input);
                let raw_out = decode_animation_rgba(engine, &recon);
                match (raw_in, raw_out) {
                    (Some(a), Some(b)) if a.len() == b.len() && !a.is_empty() => {
                        let frame_bytes = if in_frames > 0 {
                            a.len() / in_frames as usize
                        } else {
                            a.len()
                        };
                        let mut exact_frames = 0usize;
                        let mut max_diff = 0u8;
                        let mut diff_pixels = 0usize;
                        if frame_bytes > 0 && a.len() % frame_bytes == 0 {
                            for i in 0..(a.len() / frame_bytes) {
                                let fa = &a[i * frame_bytes..(i + 1) * frame_bytes];
                                let fb = &b[i * frame_bytes..(i + 1) * frame_bytes];
                                if fa == fb {
                                    exact_frames += 1;
                                }
                                for j in (0..frame_bytes).step_by(4) {
                                    if fa[j..j + 4] != fb[j..j + 4] {
                                        diff_pixels += 1;
                                    }
                                    for k in 0..4 {
                                        max_diff = max_diff.max(fa[j + k].abs_diff(fb[j + k]));
                                    }
                                }
                            }
                        }
                        // アルファ: 入力に半透明/透明画素があり、出力でも保持されているか
                        let alpha_in = a.chunks_exact(4).any(|px| px[3] < 255);
                        let alpha_out = b.chunks_exact(4).any(|px| px[3] < 255);
                        o.details.push(vdetail(
                            crate::i18n::t("k0372"),
                            if alpha_in { crate::i18n::t("k0373") } else { crate::i18n::t("k0374") },
                            if alpha_out { crate::i18n::t("k0207") } else { crate::i18n::t("k0208") },
                            if alpha_in == alpha_out { crate::i18n::t("k0347") } else { crate::i18n::t("k0348") },
                        ));
                        if alpha_in && !alpha_out {
                            o.lost.push(crate::i18n::t("k0372").into());
                            o.detected.push("ALPHA-LOSS".into());
                        } else if alpha_in {
                            o.kept.push(crate::i18n::t("k0372").into());
                        }
                        if max_diff == 0 {
                            o.pixel_match = Some(true);
                            o.kept.push(crate::i18n::tf("k0146", &[format!("{}", exact_frames), format!("{}", in_frames)]));
                            o.details.push(vdetail(
                                crate::i18n::t("k0375"),
                                crate::i18n::tf("k0114", &[format!("{}", in_frames)]),
                                crate::i18n::tf("k0114", &[format!("{}", in_frames)]),
                                crate::i18n::t("k0347"),
                            ));
                        } else {
                            o.pixel_match = Some(false);
                            o.unverified.push(crate::i18n::tf("k0147", &[format!("{}", exact_frames), format!("{}", in_frames), format!("{}", diff_pixels), format!("{}", max_diff)]));
                            o.details.push(vdetail(
                                crate::i18n::t("k0375"),
                                crate::i18n::tf("k0114", &[format!("{}", in_frames)]),
                                crate::i18n::tf("k0148", &[format!("{}", exact_frames), format!("{}", diff_pixels), format!("{}", max_diff)]),
                                crate::i18n::t("k0348"),
                            ));
                        }
                    }
                    _ => {
                        o.unverified
                            .push(crate::i18n::t("k0376").into());
                        o.details.push(vdetail(
                            crate::i18n::t("k0375"),
                            crate::i18n::tf("k0114", &[format!("{}", in_frames)]),
                            crate::i18n::t("k0377"),
                            crate::i18n::t("k0367"),
                        ));
                        o.details.push(vdetail(
                            crate::i18n::t("k0372"),
                            crate::i18n::t("k0378"),
                            crate::i18n::t("k0377"),
                            crate::i18n::t("k0367"),
                        ));
                    }
                }
            }
            let _ = std::fs::remove_file(&recon);
        }
        if !roundtrip_done {
            o.unverified.push(
                crate::i18n::t("k0379").into(),
            );
            for item in [crate::i18n::t("k0258"), crate::i18n::t("k0370"), crate::i18n::t("k0375"), crate::i18n::t("k0372")] {
                if !o.details.iter().any(|d| d.item == item) {
                    o.details.push(vdetail(item, crate::i18n::t("k0380"), crate::i18n::t("k0366"), crate::i18n::t("k0367")));
                }
            }
        }
        if in_apng.is_none() {
            // GIF等: ループ・表示時間の詳細は未検証として明示
            o.unverified
                .push(crate::i18n::t("k0381").into());
        }
        o.unverified.push(crate::i18n::t("k0382").into());
        o.details.push(vdetail(
            crate::i18n::t("k0383"),
            crate::i18n::t("k0207"),
            crate::i18n::t("k0265"),
            crate::i18n::t("k0367"),
        ));
        if !o.lost.is_empty() {
            o.result = "COMPLETED WITH LOSS".into();
        } else if o.pixel_match == Some(true) && o.unverified.is_empty() {
            o.result = "VERIFIED PIXEL MATCH".into();
        }
        return Some(o);
    }
    None
}

fn verify_image(
    engine: &Engine,
    input: &Path,
    output: &Path,
    analysis: &Analysis,
) -> VerifyOutcome {
    if let Some(o) = verify_image_special(engine, input, output, analysis) {
        return o;
    }
    let mut kept = Vec::new();
    let mut lost = Vec::new();
    let mut unverified = Vec::new();
    let mut detected = Vec::new();
    let original_restored: Option<bool> = None;
    let in_p = analysis.probe.clone().unwrap_or_default();
    let in_v = in_p.video().cloned().unwrap_or_default();
    let out_p = match probe(engine, output, true) {
        Ok(p) => p,
        Err(e) => {
            return VerifyOutcome {
                result: "VERIFICATION FAILED".into(),
                kept,
                lost,
                unverified: vec![crate::i18n::tf("k0136", &[format!("{}", e)])],
                detected,
                pixel_match: None,
                original_restored: None,
                details: vec![],
            }
        }
    };
    let out_v = out_p.video().cloned().unwrap_or_default();
    if in_v.width == out_v.width && in_v.height == out_v.height {
        kept.push(crate::i18n::tf("k0131", &[format!("{}", in_v.width.unwrap_or(0)), format!("{}", in_v.height.unwrap_or(0))]));
    } else {
        lost.push(crate::i18n::t("k0353").into());
        detected.push("FRAME-LOSS".into());
    }
    if in_v.has_alpha() && !out_v.has_alpha() {
        lost.push(crate::i18n::t("k0372").into());
        detected.push("ALPHA-LOSS".into());
    } else if in_v.has_alpha() {
        kept.push(crate::i18n::t("k0372").into());
    }
    if out_v.bit_depth() < in_v.bit_depth() {
        lost.push(crate::i18n::tf("k0149", &[format!("{}", in_v.bit_depth()), format!("{}", out_v.bit_depth())]));
        detected.push("BIT-DEPTH-LOSS".into());
    } else {
        kept.push(crate::i18n::tf("k0150", &[format!("{}", in_v.bit_depth())]));
    }
    let in_frames = in_v.nb_frames.unwrap_or(1);
    let out_frames = out_v.nb_frames.unwrap_or(1);
    if out_frames < in_frames {
        lost.push(crate::i18n::tf("k0138", &[format!("{}", in_frames), format!("{}", out_frames)]));
        detected.push("FRAME-LOSS".into());
    } else if in_frames > 1 {
        kept.push(crate::i18n::tf("k0151", &[format!("{}", in_frames)]));
        unverified.push(crate::i18n::t("k0384").into());
    }
    unverified.push(crate::i18n::t("k0382").into());

    // 画素比較（画素保持が予測される場合）
    let expect_pixel = analysis
        .losses
        .iter()
        .any(|l| l == "PIXEL-PRESERVED" || l == "LOSSLESS");
    let mut pixel_match: Option<bool> = None;
    if expect_pixel {
        let depth = in_v.bit_depth().max(out_v.bit_depth());
        let h_in = decode_first_frame_hash(engine, input, depth);
        let h_out = decode_first_frame_hash(engine, output, depth);
        pixel_match = match (h_in, h_out) {
            (Some(a), Some(b)) => Some(a == b),
            _ => None,
        };
        match pixel_match {
            Some(true) => kept.push(crate::i18n::t("k0385").into()),
            Some(false) => lost.push(crate::i18n::t("k0386").into()),
            None => unverified.push(crate::i18n::t("k0358").into()),
        }
    }
    let result = if expect_pixel && pixel_match == Some(false) {
        "VERIFICATION FAILED"
    } else if expect_pixel && pixel_match == Some(true) && lost.is_empty() {
        "VERIFIED PIXEL MATCH"
    } else if analysis.losses.iter().any(|l| {
        matches!(
            l.as_str(),
            "LOSSY" | "ALPHA-LOSS" | "BIT-DEPTH-LOSS" | "FRAME-LOSS" | "COLOR-LOSS"
        )
    }) {
        "COMPLETED WITH LOSS"
    } else if !unverified.is_empty() {
        "PARTIALLY VERIFIED"
    } else {
        "VERIFIED LOSSLESS"
    }
    .to_string();
    VerifyOutcome {
        result,
        kept,
        lost,
        unverified,
        detected,
        pixel_match,
        original_restored,
        details: vec![],
    }
}

fn verify_video(
    engine: &Engine,
    input: &Path,
    output: &Path,
    analysis: &Analysis,
) -> VerifyOutcome {
    if analysis.plan.copy_file {
        let mut o = VerifyOutcome::new("VERIFIED LOSSLESS");
        match (sha256_file(input), sha256_file(output)) {
            (Ok(a), Ok(b)) if a == b => {
                o.kept.push(crate::i18n::t("k0350").into());
                o.pixel_match = Some(true);
            }
            (Ok(_), Ok(_)) => {
                o.result = "VERIFICATION FAILED".into();
                o.lost.push(crate::i18n::t("k0351").into());
                o.pixel_match = Some(false);
            }
            _ => {
                o.result = "PARTIALLY VERIFIED".into();
                o.unverified.push(crate::i18n::t("k0352").into());
            }
        }
        return o;
    }
    let mut kept = Vec::new();
    let mut lost = Vec::new();
    let mut unverified = Vec::new();
    let mut detected = Vec::new();
    let mut pixel_match: Option<bool> = None;
    let original_restored: Option<bool> = None;
    let mut details: Vec<VerifyDetail> = Vec::new();
    let in_p = analysis.probe.clone().unwrap_or_default();
    let out_p = match probe(engine, output, false) {
        Ok(p) => p,
        Err(e) => {
            return VerifyOutcome {
                result: "VERIFICATION FAILED".into(),
                kept,
                lost,
                unverified: vec![crate::i18n::tf("k0136", &[format!("{}", e)])],
                detected,
                pixel_match: None,
                original_restored: None,
                details: vec![],
            }
        }
    };
    let in_v = in_p.video().cloned().unwrap_or_default();
    let out_v = out_p.video().cloned().unwrap_or_default();
    if in_v.width == out_v.width && in_v.height == out_v.height {
        kept.push(crate::i18n::tf("k0131", &[format!("{}", in_v.width.unwrap_or(0)), format!("{}", in_v.height.unwrap_or(0))]));
    } else {
        lost.push(crate::i18n::t("k0353").into());
    }
    match (in_v.fps(), out_v.fps()) {
        (Some(a), Some(b)) if (a - b).abs() < 0.01 => {
            kept.push(crate::i18n::tf("k0152", &[format!("{:.3}", a)]))
        }
        (Some(a), Some(b)) => lost.push(crate::i18n::tf("k0153", &[format!("{:.3}", a), format!("{:.3}", b)])),
        _ => unverified.push(crate::i18n::t("k0297").into()),
    }
    match (in_p.duration, out_p.duration) {
        (Some(a), Some(b)) if (a - b).abs() < 0.5 => {
            kept.push(crate::i18n::tf("k0154", &[format!("{:.2}", a)]))
        }
        (Some(a), Some(b)) => lost.push(crate::i18n::tf("k0155", &[format!("{:.2}", a), format!("{:.2}", b)])),
        _ => unverified.push(crate::i18n::t("k0387").into()),
    }
    let codec_ok = match &analysis.plan.video_encode {
        None => out_v.codec_name == in_v.codec_name,
        Some(c) => &out_v.codec_name == c,
    };
    if codec_ok {
        kept.push(crate::i18n::tf("k0156", &[format!("{}", out_v.codec_name)]));
    } else {
        lost.push(crate::i18n::tf("k0157", &[format!("{}", out_v.codec_name)]));
    }
    if out_p.audios().len() == in_p.audios().len() {
        if !in_p.audios().is_empty() {
            kept.push(crate::i18n::tf("k0158", &[format!("{}", in_p.audios().len())]));
        }
    } else {
        lost.push(crate::i18n::tf("k0159", &[format!("{}", in_p.audios().len()), format!("{}", out_p.audios().len())]));
        detected.push("AUDIO-LOSS".into());
    }
    if out_p.subtitles().len() == in_p.subtitles().len() {
        if !in_p.subtitles().is_empty() {
            kept.push(crate::i18n::tf("k0160", &[format!("{}", in_p.subtitles().len())]));
        }
    } else {
        lost.push(crate::i18n::tf("k0161", &[format!("{}", in_p.subtitles().len()), format!("{}", out_p.subtitles().len())]));
        detected.push("METADATA-LOSS".into());
    }
    if in_p.chapters > 0 {
        if out_p.chapters == in_p.chapters {
            kept.push(crate::i18n::tf("k0162", &[format!("{}", in_p.chapters)]));
        } else {
            lost.push(crate::i18n::tf("k0163", &[format!("{}", in_p.chapters), format!("{}", out_p.chapters)]));
            detected.push("METADATA-LOSS".into());
        }
    }
    if !analysis.plan.video_lossless {
        unverified.push(crate::i18n::t("k0388").into());
    }
    unverified.push(crate::i18n::t("k0389").into());
    if in_v.is_hdr() {
        unverified.push(crate::i18n::t("k0390").into());
    }

    // Remux検証: ストリームハッシュ比較
    let is_remux = analysis.plan.video_encode.is_none() && !analysis.plan.audio_reencode;
    let mut remux_verified = false;
    if is_remux {
        let h_in = stream_hash(engine, input, in_v.index);
        let h_out = out_p
            .video()
            .and_then(|ov| stream_hash(engine, output, ov.index));
        match (h_in, h_out) {
            (Some(a), Some(b)) if a == b => {
                remux_verified = true;
                kept.push(crate::i18n::t("k0391").into());
            }
            (Some(_), Some(_)) => {
                unverified.push(
                    crate::i18n::t("k0392").into(),
                );
            }
            _ => unverified.push(crate::i18n::t("k0393").into()),
        }
    }
    // Lossless Encoding検証: 「画素完全一致」の定義を項目別に判定する。
    // framemd5はデコード後各フレームのプレーンデータ（ピクセルフォーマット依存の
    // 生平面データ）のMD5であり、色空間タグ・音声・字幕・メタデータは含まない。
    // それらは下で別項目として判定する。
    if analysis.plan.video_lossless {
        let in_frames = framemd5_frames(engine, input, in_v.index);
        let out_frames = out_p
            .video()
            .and_then(|ov| framemd5_frames(engine, output, ov.index));
        match (&in_frames, &out_frames) {
            (Some(a), Some(b)) => {
                details.push(vdetail(
                    crate::i18n::t("k0394"),
                    crate::i18n::tf("k0114", &[format!("{}", a.len())]),
                    crate::i18n::tf("k0114", &[format!("{}", b.len())]),
                    if a.len() == b.len() { crate::i18n::t("k0347") } else { crate::i18n::t("k0348") },
                ));
                pixel_match = Some(a == b);
                details.push(vdetail(
                    crate::i18n::t("k0395"),
                    crate::i18n::tf("k0164", &[format!("{}", a.len())]),
                    crate::i18n::tf("k0164", &[format!("{}", b.len())]),
                    if a == b { crate::i18n::t("k0347") } else { crate::i18n::t("k0348") },
                ));
            }
            _ => {
                details.push(vdetail(
                    crate::i18n::t("k0396"),
                    crate::i18n::t("k0397"),
                    crate::i18n::t("k0397"),
                    crate::i18n::t("k0367"),
                ));
            }
        }
        match pixel_match {
            Some(true) => kept.push(
                crate::i18n::t("k0398").into(),
            ),
            Some(false) => lost.push(crate::i18n::t("k0399").into()),
            None => unverified.push(crate::i18n::t("k0400").into()),
        }
        // ピクセルフォーマット・ビット深度・クロマ・色空間・色範囲（画素データとは別判定）
        details.push(vdetail(
            crate::i18n::t("k0401"),
            tag_label(in_v.pix_fmt.as_deref()),
            tag_label(out_v.pix_fmt.as_deref()),
            tag_verdict(in_v.pix_fmt.as_deref(), out_v.pix_fmt.as_deref()),
        ));
        details.push(vdetail(
            crate::i18n::t("k0274"),
            format!("{}bit", in_v.bit_depth()),
            format!("{}bit", out_v.bit_depth()),
            if in_v.bit_depth() == out_v.bit_depth() {
                crate::i18n::t("k0347")
            } else {
                crate::i18n::t("k0348")
            },
        ));
        details.push(vdetail(
            crate::i18n::t("k0402"),
            in_v.chroma_subsampling(),
            out_v.chroma_subsampling(),
            if in_v.chroma_subsampling() == out_v.chroma_subsampling()
                && in_v.chroma_subsampling() != crate::i18n::t("k0197")
            {
                crate::i18n::t("k0347")
            } else if in_v.chroma_subsampling() == crate::i18n::t("k0197")
                || out_v.chroma_subsampling() == crate::i18n::t("k0197")
            {
                crate::i18n::t("k0197")
            } else {
                crate::i18n::t("k0348")
            },
        ));
        for (item, a, b) in [
            (crate::i18n::t("k0403"), &in_v.color_primaries, &out_v.color_primaries),
            (crate::i18n::t("k0404"), &in_v.color_transfer, &out_v.color_transfer),
            (crate::i18n::t("k0405"), &in_v.color_space, &out_v.color_space),
            (crate::i18n::t("k0406"), &in_v.color_range, &out_v.color_range),
        ] {
            details.push(vdetail(
                item,
                tag_label(a.as_deref()),
                tag_label(b.as_deref()),
                tag_verdict(a.as_deref(), b.as_deref()),
            ));
        }
        if in_v.pix_fmt != out_v.pix_fmt {
            unverified.push(
                crate::i18n::t("k0407")
                    .into(),
            );
        }
    }
    // 音声検証（映像画素とは別判定。トラック単位）
    {
        let in_audios = in_p.audios();
        let out_audios = out_p.audios();
        for (i, ia) in in_audios.iter().enumerate() {
            let class = classify_audio_codec(&ia.codec_name);
            let act = analysis
                .plan
                .audio_actions
                .get(i)
                .copied()
                .unwrap_or(AudioAction::Copy);
            let oa = out_audios.get(i);
            match act {
                AudioAction::Copy => {
                    details.push(vdetail(
                        &crate::i18n::tf("k0165", &[format!("{}", i + 1), format!("{}", ia.codec_name), format!("{}", class.label())]),
                        ia.codec_name.clone(),
                        oa.map(|o| o.codec_name.clone())
                            .unwrap_or_else(|| crate::i18n::t("k0208").into()),
                        if oa.map(|o| o.codec_name.as_str()) == Some(ia.codec_name.as_str()) {
                            crate::i18n::t("k0408")
                        } else {
                            crate::i18n::t("k0348")
                        },
                    ));
                }
                AudioAction::Alac => {
                    let ch = ia.channels.unwrap_or(2);
                    let rate = ia.sample_rate.unwrap_or(48000);
                    let h_in = audio_sample_hash(engine, input, ia.index, ch, rate);
                    let h_out = oa.and_then(|o| audio_sample_hash(engine, output, o.index, ch, rate));
                    let (verdict, sample_note) = match (&h_in, &h_out) {
                        (Some((a, na)), Some((b, nb))) if a == b && na == nb => {
                            (crate::i18n::t("k0347"), crate::i18n::tf("k0166", &[format!("{}", na)]))
                        }
                        (Some((_, na)), Some((_, nb))) => {
                            (crate::i18n::t("k0348"), crate::i18n::tf("k0167", &[format!("{}", na), format!("{}", nb)]))
                        }
                        _ => (crate::i18n::t("k0367"), crate::i18n::t("k0409").into()),
                    };
                    let kind_note = match class {
                        AudioClass::Lossless => {
                            crate::i18n::t("k0410")
                        }
                        AudioClass::Lossy => {
                            crate::i18n::t("k0411")
                        }
                        AudioClass::Unknown => {
                            crate::i18n::t("k0412")
                        }
                    };
                    details.push(vdetail(
                        &crate::i18n::tf("k0168", &[format!("{}", i + 1), format!("{}", ia.codec_name), format!("{}", class.label())]),
                        format!("{} {sample_note}", ia.codec_name),
                        format!("alac（{kind_note}）"),
                        verdict,
                    ));
                    match (class, verdict) {
                        (AudioClass::Lossless, v) if v == crate::i18n::t("k0347") => kept.push(crate::i18n::tf("k0169", &[format!("{}", i + 1), format!("{}", sample_note)])),
                        (AudioClass::Lossless, v) if v == crate::i18n::t("k0348") => lost.push(crate::i18n::tf("k0170", &[format!("{}", i + 1), format!("{}", sample_note)])),
                        (AudioClass::Lossless, _) => unverified.push(crate::i18n::tf("k0171", &[format!("{}", i + 1)])),
                        (_, v) if v == crate::i18n::t("k0347") => kept.push(crate::i18n::tf("k0172", &[format!("{}", i + 1), format!("{}", kind_note), format!("{}", sample_note)])),
                        (_, v) if v == crate::i18n::t("k0348") => unverified.push(crate::i18n::tf("k0173", &[format!("{}", i + 1), format!("{}", kind_note), format!("{}", sample_note)])),
                        _ => unverified.push(crate::i18n::tf("k0174", &[format!("{}", i + 1), format!("{}", kind_note)])),
                    }
                }
                AudioAction::Opus | AudioAction::Aac => {
                    details.push(vdetail(
                        &crate::i18n::tf("k0165", &[format!("{}", i + 1), format!("{}", ia.codec_name), format!("{}", class.label())]),
                        ia.codec_name.clone(),
                        oa.map(|o| o.codec_name.clone())
                            .unwrap_or_else(|| crate::i18n::t("k0208").into()),
                        crate::i18n::t("k0413"),
                    ));
                }
            }
        }
        // 字幕・メタデータは映像画素・音声とは別判定
        details.push(vdetail(
            crate::i18n::t("k0414"),
            crate::i18n::tf("k0125", &[format!("{}", in_p.subtitles().len())]),
            crate::i18n::tf("k0125", &[format!("{}", out_p.subtitles().len())]),
            if in_p.subtitles().len() == out_p.subtitles().len() {
                crate::i18n::t("k0415")
            } else {
                crate::i18n::t("k0348")
            },
        ));
        details.push(vdetail(
            crate::i18n::t("k0325"),
            crate::i18n::tf("k0125", &[format!("{}", in_p.chapters)]),
            crate::i18n::tf("k0125", &[format!("{}", out_p.chapters)]),
            if in_p.chapters == out_p.chapters {
                crate::i18n::t("k0416")
            } else {
                crate::i18n::t("k0348")
            },
        ));
        details.push(vdetail(
            crate::i18n::t("k0383"),
            crate::i18n::t("k0207"),
            crate::i18n::t("k0417"),
            crate::i18n::t("k0367"),
        ));
    }
    let has_loss = analysis.losses.iter().any(|l| {
        matches!(
            l.as_str(),
            "LOSSY"
                | "ALPHA-LOSS"
                | "BIT-DEPTH-LOSS"
                | "FRAME-LOSS"
                | "COLOR-LOSS"
                | "AUDIO-LOSS"
                | "HDR-LOSS"
                | "METADATA-LOSS"
        )
    });
    let result = if !codec_ok || pixel_match == Some(false) {
        "VERIFICATION FAILED"
    } else if analysis.plan.video_lossless && pixel_match == Some(true) && lost.is_empty() {
        "VERIFIED LOSSLESS"
    } else if remux_verified && !has_loss {
        "VERIFIED REMUX"
    } else if has_loss {
        "COMPLETED WITH LOSS"
    } else if remux_verified {
        "VERIFIED REMUX"
    } else {
        "PARTIALLY VERIFIED"
    }
    .to_string();
    VerifyOutcome {
        result,
        kept,
        lost,
        unverified,
        detected,
        pixel_match,
        original_restored,
        details,
    }
}

/// cjxl/djxl等の外部ツールをキャンセル監視付きで実行する
pub fn run_tool(
    prog: &Path,
    args: &[String],
    cancel: &Arc<AtomicBool>,
) -> RunResult {
    let mut child: Child = match base_command(prog)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            return RunResult {
                success: false,
                cancelled: false,
                stderr_tail: crate::i18n::tf("k0175", &[format!("{}", prog.display()), format!("{}", e)]),
            }
        }
    };
    let stderr_thread = child.stderr.take().map(|se| {
        std::thread::spawn(move || {
            let mut buf = String::new();
            let _ = BufReader::new(se).read_to_string(&mut buf);
            buf
        })
    });
    let stdout_thread = child.stdout.take().map(|so| {
        std::thread::spawn(move || {
            let mut buf = String::new();
            let _ = BufReader::new(so).read_to_string(&mut buf);
            buf
        })
    });
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if cancel.load(Ordering::SeqCst) {
                    let _ = child.kill();
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(_) => break None,
        }
    };
    let mut tail = stderr_thread.and_then(|t| t.join().ok()).unwrap_or_default();
    if let Some(out) = stdout_thread.and_then(|t| t.join().ok()) {
        if !out.trim().is_empty() {
            tail.push_str(&out);
        }
    }
    RunResult {
        success: status.map(|st| st.success()).unwrap_or(false),
        cancelled: cancel.load(Ordering::SeqCst),
        stderr_tail: tail,
    }
}

// ---------- 変換オーケストレーション ----------
pub fn convert(
    engine: &Engine,
    input: &Path,
    output: &Path,
    kind: MediaKind,
    settings: &Settings,
    allow_loss: bool,
    cancel: &Arc<AtomicBool>,
    progress: &dyn Fn(f32, String),
) -> Report {
    let in_size = std::fs::metadata(input).map(|m| m.len()).unwrap_or(0);
    let src_mtime = std::fs::metadata(input).and_then(|m| m.modified()).ok();
    let analysis = analyze(engine, input, kind, settings);
    let mut report = Report {
        input: input.to_string_lossy().into(),
        output: output.to_string_lossy().into(),
        in_format: analysis.in_format.clone(),
        out_format: analysis.out_format.clone(),
        method: analysis.method.clone(),
        predicted_losses: analysis.losses.clone(),
        detected_losses: vec![],
        kept: vec![],
        lost: vec![],
        unverified: vec![],
        in_size,
        out_size: 0,
        size_delta: 0,
        size_delta_percent: 0.0,
        size_comparison: String::new(),
        pixel_match: None,
        original_restored: None,
        verification_details: vec![],
        result: "VERIFICATION UNAVAILABLE".into(),
        engine_version: engine.version.clone(),
        error: None,
    };
    if let Some(reason) = &analysis.unsupported {
        report.result = "NOT EXECUTED".into();
        report.error = Some(crate::i18n::tf("k0021", &[format!("{}", reason)]));
        return report;
    }
    if let Some(reason) = &analysis.blocked {
        report.result = "NOT EXECUTED".into();
        report.error = Some(crate::i18n::tf("k0022", &[format!("{}", reason)]));
        return report;
    }
    if analysis.needs_permission && !allow_loss {
        report.result = "NOT EXECUTED".into();
        report.error = Some(crate::i18n::tf("k0176", &[format!("{}", analysis.losses_label())]));
        return report;
    }
    if paths_equal(input, output) {
        report.result = "NOT EXECUTED".into();
        report.error = Some(crate::i18n::t("k0418").into());
        return report;
    }
    if let Some(parent) = output.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            report.error = Some(crate::i18n::tf("k0177", &[format!("{}", e)]));
            return report;
        }
    }
    // 一時ファイル（完成前に正式拡張子で公開しない）
    let part = {
        let name = output
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "output".into());
        let unique = format!(
            ".{name}.{}.{}.part.{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
            settings.out_format.to_lowercase()
        );
        output.with_file_name(unique)
    };
    progress(0.0, crate::i18n::t("k0057").into());
    let run = if analysis.plan.copy_file {
        match std::fs::copy(input, &part) {
            Ok(_) => RunResult {
                success: true,
                cancelled: cancel.load(Ordering::SeqCst),
                stderr_tail: String::new(),
            },
            Err(e) => RunResult {
                success: false,
                cancelled: false,
                stderr_tail: crate::i18n::tf("k0178", &[format!("{}", e)]),
            },
        }
    } else if analysis.plan.jpeg_recompression || analysis.plan.cjxl_lossless {
        match &engine.cjxl {
            Some(cjxl) => {
                let mut args: Vec<String> = vec![
                    input.to_string_lossy().into(),
                    part.to_string_lossy().into(),
                ];
                if analysis.plan.jpeg_recompression {
                    args.push("--lossless_jpeg=1".into());
                } else {
                    args.extend(["-d".into(), "0".into()]);
                }
                progress(0.1, crate::i18n::t("k0419").into());
                run_tool(cjxl, &args, cancel)
            }
            None => RunResult {
                success: false,
                cancelled: false,
                stderr_tail: crate::i18n::t("k0420").into(),
            },
        }
    } else if analysis.plan.jxl_restore_jpeg {
        match &engine.djxl {
            Some(djxl) => {
                let args: Vec<String> = vec![
                    input.to_string_lossy().into(),
                    part.to_string_lossy().into(),
                ];
                progress(0.1, crate::i18n::t("k0421").into());
                let r = run_tool(djxl, &args, cancel);
                if r.success && !r.stderr_tail.contains("Reconstructed to JPEG") {
                    // 復元ではなく画素デコードだった場合は成功扱いにしない
                    RunResult {
                        success: false,
                        cancelled: r.cancelled,
                        stderr_tail: crate::i18n::tf("k0179", &[format!("{}", r.stderr_tail.lines().last().unwrap_or(""))]),
                    }
                } else {
                    r
                }
            }
            None => RunResult {
                success: false,
                cancelled: false,
                stderr_tail: crate::i18n::t("k0422").into(),
            },
        }
    } else {
        let args = match kind {
            MediaKind::Image => ffmpeg_image_args(input, &part, settings, &analysis),
            MediaKind::Video => ffmpeg_video_args(input, &part, settings, &analysis),
        };
        let duration = analysis.probe.as_ref().and_then(|p| p.duration);
        run_ffmpeg(engine, &args, duration, cancel, progress)
    };
    if run.cancelled {
        let _ = std::fs::remove_file(&part);
        report.result = "NOT EXECUTED".into();
        report.error = Some(crate::i18n::t("k0423").into());
        return report;
    }
    if !run.success || !part.is_file() {
        let _ = std::fs::remove_file(&part);
        report.error = Some(crate::i18n::tf("k0180", &[format!("{}", run.stderr_tail.lines().last().unwrap_or(crate::i18n::t("k0433")))]));
        report.unverified.push(run.stderr_tail);
        return report;
    }
    progress(0.95, crate::i18n::t("k0424").into());
    let verify = match kind {
        MediaKind::Image => verify_image(engine, input, &part, &analysis),
        MediaKind::Video => verify_video(engine, input, &part, &analysis),
    };
    report.result = verify.result;
    report.verification_details = verify.details;
    report.kept = verify.kept;
    report.lost = verify.lost;
    report.unverified = verify.unverified;
    report.detected_losses = verify.detected;
    report.pixel_match = verify.pixel_match;
    report.original_restored = verify.original_restored;
    // 正式名へリネーム（同一ボリューム内）
    if output.exists() {
        if settings.collision == Collision::Overwrite {
            let _ = std::fs::remove_file(output);
        } else {
            let _ = std::fs::remove_file(&part);
            report.error = Some(crate::i18n::t("k0425").into());
            report.result = "NOT EXECUTED".into();
            return report;
        }
    }
    if let Err(e) = std::fs::rename(&part, output) {
        let _ = std::fs::remove_file(&part);
        report.error = Some(crate::i18n::tf("k0181", &[format!("{}", e)]));
        return report;
    }
    report.out_size = std::fs::metadata(output).map(|m| m.len()).unwrap_or(0);
    let (delta, percent, comparison) = size_comparison(in_size, report.out_size);
    report.size_delta = delta;
    report.size_delta_percent = percent;
    report.size_comparison = comparison;
    // 元ファイル不変更の簡易確認（サイズ＋更新時刻）
    let after_size = std::fs::metadata(input).map(|m| m.len()).unwrap_or(0);
    let after_mtime = std::fs::metadata(input).and_then(|m| m.modified()).ok();
    if after_size != in_size || after_mtime != src_mtime {
        report
            .unverified
            .push(crate::i18n::t("k0426").into());
    }
    progress(1.0, crate::i18n::t("k0427").into());
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoders() -> HashSet<String> {
        [
            "png", "mjpeg", "libwebp", "libwebp_anim", "gif", "bmp", "tiff", "libaom-av1",
            "libjxl", "libx264", "libx265", "libsvtav1", "aac", "libopus",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }
    fn image_probe(codec: &str, pix: &str, frames: u64) -> Probe {
        Probe {
            streams: vec![StreamInfo {
                index: 0,
                codec_type: "video".into(),
                codec_name: codec.into(),
                width: Some(100),
                height: Some(80),
                pix_fmt: Some(pix.into()),
                nb_frames: Some(frames),
                ..Default::default()
            }],
            format_name: codec.into(),
            ..Default::default()
        }
    }
    fn video_probe(vcodec: &str, acodec: Option<&str>, sub: Option<&str>) -> Probe {
        let mut streams = vec![StreamInfo {
            index: 0,
            codec_type: "video".into(),
            codec_name: vcodec.into(),
            width: Some(320),
            height: Some(240),
            pix_fmt: Some("yuv420p".into()),
            avg_frame_rate: Some("30/1".into()),
            ..Default::default()
        }];
        if let Some(a) = acodec {
            streams.push(StreamInfo {
                index: 1,
                codec_type: "audio".into(),
                codec_name: a.into(),
                channels: Some(2),
                sample_rate: Some(48000),
                ..Default::default()
            });
        }
        if let Some(s) = sub {
            streams.push(StreamInfo {
                index: 2,
                codec_type: "subtitle".into(),
                codec_name: s.into(),
                ..Default::default()
            });
        }
        Probe {
            streams,
            format_name: "matroska".into(),
            duration: Some(2.0),
            ..Default::default()
        }
    }

    #[test]
    fn transparent_png_to_jpg_warns_alpha_and_lossy() {
        let mut s = Settings::default_for(MediaKind::Image);
        s.out_format = "jpg".into();
        let a = analyze_probe(
            Path::new("a.png"),
            MediaKind::Image,
            &s,
            image_probe("png", "rgba", 1),
            &encoders(),
        );
        assert!(a.losses.contains(&"ALPHA-LOSS".to_string()));
        assert!(a.losses.contains(&"LOSSY".to_string()));
        assert!(a.needs_permission);
    }

    #[test]
    fn png_to_webp_lossless_pixel_preserved() {
        let mut s = Settings::default_for(MediaKind::Image);
        s.out_format = "webp".into();
        let a = analyze_probe(
            Path::new("a.png"),
            MediaKind::Image,
            &s,
            image_probe("png", "rgba", 1),
            &encoders(),
        );
        assert!(a.losses.contains(&"PIXEL-PRESERVED".to_string()));
        assert!(!a.losses.contains(&"LOSSY".to_string()));
    }

    #[test]
    fn bit16_png_to_webp_bit_depth_loss() {
        let mut s = Settings::default_for(MediaKind::Image);
        s.out_format = "webp".into();
        let a = analyze_probe(
            Path::new("a.png"),
            MediaKind::Image,
            &s,
            image_probe("png", "rgba64be", 1),
            &encoders(),
        );
        assert!(a.losses.contains(&"BIT-DEPTH-LOSS".to_string()));
        assert!(a.needs_permission);
    }

    #[test]
    fn animated_gif_to_png_frame_loss() {
        let s = Settings::default_for(MediaKind::Image); // png
        let a = analyze_probe(
            Path::new("a.gif"),
            MediaKind::Image,
            &s,
            image_probe("gif", "bgra", 10),
            &encoders(),
        );
        assert!(a.losses.contains(&"FRAME-LOSS".to_string()));
    }

    #[test]
    fn mkv_h264_to_mp4_is_remux_no_permission() {
        let s = Settings::default_for(MediaKind::Video); // mp4 auto
        let a = analyze_probe(
            Path::new("a.mkv"),
            MediaKind::Video,
            &s,
            video_probe("h264", Some("aac"), None),
            &encoders(),
        );
        assert_eq!(a.losses, vec!["REMUX".to_string()]);
        assert!(!a.needs_permission);
        assert!(a.plan.video_encode.is_none());
    }

    #[test]
    fn mp4_h264_to_h265_reencode_needs_permission() {
        let mut s = Settings::default_for(MediaKind::Video);
        s.video_codec = VideoCodecChoice::H265;
        let a = analyze_probe(
            Path::new("a.mp4"),
            MediaKind::Video,
            &s,
            video_probe("h264", Some("aac"), None),
            &encoders(),
        );
        assert_eq!(a.plan.video_encode.as_deref(), Some("hevc"));
        assert!(a.losses.contains(&"LOSSY".to_string()));
        assert!(a.needs_permission);
        assert!(!a.plan.audio_reencode);
    }

    #[test]
    fn same_codec_explicit_is_copy() {
        let mut s = Settings::default_for(MediaKind::Video);
        s.video_codec = VideoCodecChoice::Av1;
        let a = analyze_probe(
            Path::new("a.mp4"),
            MediaKind::Video,
            &s,
            video_probe("av1", Some("aac"), None),
            &encoders(),
        );
        assert!(a.plan.video_encode.is_none());
        assert!(!a.needs_permission);
    }

    #[test]
    fn webm_h264_unsupported() {
        let mut s = Settings::default_for(MediaKind::Video);
        s.out_format = "webm".into();
        s.video_codec = VideoCodecChoice::H264;
        let a = analyze_probe(
            Path::new("a.mp4"),
            MediaKind::Video,
            &s,
            video_probe("h264", Some("aac"), None),
            &encoders(),
        );
        assert!(a.unsupported.is_some());
    }

    #[test]
    fn subtitle_mkv_to_mp4_warns_metadata_loss() {
        let s = Settings::default_for(MediaKind::Video);
        let a = analyze_probe(
            Path::new("a.mkv"),
            MediaKind::Video,
            &s,
            video_probe("h264", Some("aac"), Some("ass")),
            &encoders(),
        );
        assert!(a.losses.contains(&"METADATA-LOSS".to_string()));
        assert!(a.needs_permission);
        assert_eq!(a.plan.subtitle, SubAction::MovText);
    }

    #[test]
    fn webp_animation_chunk_count() {
        // 最小のRIFF/WEBP + ANMF x3
        let mut data = Vec::new();
        data.extend_from_slice(b"RIFF");
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(b"WEBP");
        for _ in 0..3 {
            data.extend_from_slice(b"ANMF");
            data.extend_from_slice(&4u32.to_le_bytes());
            data.extend_from_slice(&[0u8; 4]);
        }
        assert_eq!(count_animation_chunks_bytes(&data), Some(3));
        assert_eq!(count_animation_chunks_bytes(b"not webp"), None);
    }

    #[test]
    fn separate_categories() {
        assert!(separate_category_reason("cr2").is_some());
        assert!(separate_category_reason("svg").is_some());
        assert!(separate_category_reason("psd").is_some());
        assert!(separate_category_reason("png").is_none());
    }

    #[test]
    fn collision_rename_and_source_protection() {
        let dir = std::env::temp_dir().join(format!("mc-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("a.png");
        std::fs::write(&src, b"x").unwrap();
        let mut s = Settings::default_for(MediaKind::Image);
        s.same_folder = true;
        // png->png 同名: 連番
        let out = resolve_output(&src, None, &s).unwrap().unwrap();
        assert_ne!(out, src);
        assert!(out.to_string_lossy().contains("(1)"));
        // 上書き指定でも元ファイルは守る
        s.collision = Collision::Overwrite;
        assert!(resolve_output(&src, None, &s).is_err());
        // スキップ
        s.collision = Collision::Skip;
        assert!(resolve_output(&src, None, &s).unwrap().is_none());
        std::fs::remove_dir_all(&dir).ok();
    }
    fn ctx_with_tools() -> AnalysisContext {
        AnalysisContext {
            encoders: encoders(),
            has_cjxl: true,
            has_djxl: true,
            jxl_reconstruction: None,
        }
    }

    #[test]
    fn jpeg_to_jxl_auto_is_recompression() {
        let mut s = Settings::default_for(MediaKind::Image);
        s.out_format = "jxl".into();
        let a = analyze_probe_ctx(
            Path::new("a.jpg"),
            MediaKind::Image,
            &s,
            image_probe("mjpeg", "yuvj420p", 1),
            &ctx_with_tools(),
        );
        assert!(a.plan.jpeg_recompression);
        assert!(a.method.contains("JPEG Recompression"));
        assert!(!a.needs_permission);
        assert!(a.blocked.is_none());
    }

    #[test]
    fn jpeg_to_jxl_without_cjxl_is_blocked_not_fallback() {
        let mut s = Settings::default_for(MediaKind::Image);
        s.out_format = "jxl".into();
        let ctx = AnalysisContext {
            encoders: encoders(),
            ..Default::default()
        };
        let a = analyze_probe_ctx(
            Path::new("a.jpg"),
            MediaKind::Image,
            &s,
            image_probe("mjpeg", "yuvj420p", 1),
            &ctx,
        );
        assert!(a.blocked.is_some());
        assert!(!a.plan.jpeg_recompression);
        // 明示的に通常Losslessを選べば実行可能
        s.jxl_method = JxlMethod::Lossless;
        let b = analyze_probe_ctx(
            Path::new("a.jpg"),
            MediaKind::Image,
            &s,
            image_probe("mjpeg", "yuvj420p", 1),
            &ctx,
        );
        assert!(b.blocked.is_none());
        assert!(b.method.contains("通常JXL Lossless"));
    }

    #[test]
    fn same_format_image_is_copy() {
        let mut s = Settings::default_for(MediaKind::Image);
        s.out_format = "jpg".into();
        let a = analyze_probe_ctx(
            Path::new("a.jpg"),
            MediaKind::Image,
            &s,
            image_probe("mjpeg", "yuvj420p", 1),
            &ctx_with_tools(),
        );
        assert!(a.plan.copy_file);
        assert_eq!(a.losses, vec!["LOSSLESS".to_string()]);
        assert!(!a.needs_permission);
    }

    #[test]
    fn hevc_lossless_is_not_lossy() {
        let mut s = Settings::default_for(MediaKind::Video);
        s.video_codec = VideoCodecChoice::H265Lossless;
        let a = analyze_probe(
            Path::new("a.mp4"),
            MediaKind::Video,
            &s,
            video_probe("h264", Some("aac"), None),
            &encoders(),
        );
        assert!(a.plan.video_lossless);
        assert!(a.losses.contains(&"LOSSLESS".to_string()));
        assert!(!a.losses.contains(&"LOSSY".to_string()));
        assert!(!a.needs_permission);
        assert!(a.dims.iter().any(|d| d.name == "容量"));
        assert!(a.dims.iter().any(|d| d.name == "ビットストリーム直接変換"));
    }

    #[test]
    fn size_comparison_reports_increase_as_normal() {
        let (delta, percent, text) = size_comparison(6440, 1775);
        assert_eq!(delta, -4665);
        assert!(percent < -72.0 && percent > -73.0);
        assert!(text.contains("-4,665"));
        let (delta2, _, text2) = size_comparison(6440, 24079);
        assert_eq!(delta2, 17639);
        assert!(text2.contains("容量増加"));
        assert!(text2.contains("+17,639"));
    }

    #[test]
    fn route_db_covers_all_combinations() {
        // 画像: 全入力×全出力に経路が存在すること
        for input in ["png", "jpg", "webp", "gif", "bmp", "tiff", "avif", "jxl", "apng"] {
            for output in IMAGE_OUT_FORMATS {
                assert!(
                    !routes_for(input, output).is_empty(),
                    "route missing: {input} -> {output}"
                );
            }
        }
        // 動画コーデック変換: 直接変換不可とLossless経路が区別されていること
        let direct = ROUTES
            .iter()
            .find(|r| r.input == "h264" && r.output == "hevc")
            .expect("h264->hevc route");
        assert!(direct.status.contains("原理的に不可"));
        let hevc_lossless = ROUTES
            .iter()
            .find(|r| r.output == "hevc" && r.method.contains("Lossless"))
            .expect("hevc lossless route");
        assert_eq!(hevc_lossless.priority, 4);
        assert!(hevc_lossless.size_increase_possible);
        // 理論上可能・未実装が実装済みと区別されていること
        assert!(ROUTES.iter().any(|r| r.status.contains("理論上可能・未実装")));
        assert!(ROUTES.iter().all(|r| !r.status.is_empty() && !r.verified.is_empty()));
        // 優先順位は1〜5の範囲
        assert!(ROUTES.iter().all(|r| (1..=5).contains(&r.priority)));
    }

    #[test]
    fn audio_codec_classification() {
        for c in ["pcm_s16le", "pcm_f32le", "flac", "alac", "tta", "wavpack", "truehd"] {
            assert_eq!(classify_audio_codec(c), AudioClass::Lossless, "{c}");
        }
        for c in ["aac", "mp3", "opus", "vorbis", "ac3", "eac3", "adpcm_ima_wav", "wmav2"] {
            assert_eq!(classify_audio_codec(c), AudioClass::Lossy, "{c}");
        }
        // DTSはコア非可逆/HD MA可逆が混在するため不明
        assert_eq!(classify_audio_codec("dts"), AudioClass::Unknown);
    }

    #[test]
    fn flac_to_mp4_is_alac_lossless_but_opus_is_not_called_lossless() {
        let s = Settings::default_for(MediaKind::Video); // mp4 / auto
        let a = analyze_probe(
            Path::new("a.mkv"),
            MediaKind::Video,
            &s,
            video_probe("h264", Some("flac"), None),
            &encoders(),
        );
        assert_eq!(a.plan.audio_actions, vec![AudioAction::Alac]);
        assert!(!a.plan.audio_alac_lossy_source);
        assert!(a.method.contains("ALAC可逆"), "method={}", a.method);
        assert!(a.dims.iter().any(|d| d.after.contains("可逆変換")));

        let b = analyze_probe(
            Path::new("b.mkv"),
            MediaKind::Video,
            &s,
            video_probe("h264", Some("opus"), None),
            &encoders(),
        );
        assert_eq!(b.plan.audio_actions, vec![AudioAction::Alac]);
        assert!(b.plan.audio_alac_lossy_source);
        assert!(
            b.method.contains("非可逆音源からの再符号化"),
            "method={}",
            b.method
        );
        assert!(!b.method.contains("ALAC可逆"), "method={}", b.method);
        assert!(b
            .dims
            .iter()
            .any(|d| d.after.contains("可逆変換ではありません")));

        // AACはMP4へ格納可能なのでALAC化せずStream Copy優先
        let c = analyze_probe(
            Path::new("c.mkv"),
            MediaKind::Video,
            &s,
            video_probe("h264", Some("aac"), None),
            &encoders(),
        );
        assert_eq!(c.plan.audio_actions, vec![AudioAction::Copy]);
    }

    #[test]
    fn route_stage_three_levels_are_consistent() {
        for r in ROUTES {
            match r.stage {
                RouteStage::Verified => {
                    assert!(r.status.contains("実装済み"), "{} {}", r.input, r.method);
                    assert!(
                        r.verified.contains("実機検証済み") && !r.verified.contains("未検証"),
                        "{} {} verified={}",
                        r.input,
                        r.method,
                        r.verified
                    );
                }
                RouteStage::ImplementedUnverified => {
                    assert!(r.status.contains("実装済み"), "{} {}", r.input, r.method);
                    assert!(
                        r.verified.contains("未検証"),
                        "{} {} verified={}",
                        r.input,
                        r.method,
                        r.verified
                    );
                }
                RouteStage::Theoretical => {
                    assert!(r.status.contains("未実装"), "{} {}", r.input, r.method);
                }
                RouteStage::Impossible => {
                    assert!(r.status.contains("原理的に不可"), "{} {}", r.input, r.method);
                }
                RouteStage::SeparateCategory => {
                    assert!(r.status.contains("別カテゴリ"), "{} {}", r.input, r.method);
                }
            }
        }
        // 3段階すべてが存在すること
        for stage in [
            RouteStage::Theoretical,
            RouteStage::ImplementedUnverified,
            RouteStage::Verified,
        ] {
            assert!(ROUTES.iter().any(|r| r.stage == stage), "{stage:?}");
        }
        let md = routes_markdown();
        assert!(md.contains("理論上可能・未実装"));
        assert!(md.contains("実装済み・実測未検証"));
        assert!(md.contains("実装済み・実測検証済み"));
    }

    #[test]
    fn apng_parse_and_jxlinfo_durations() {
        // acTL(4フレーム,3回) + fcTL(1/10,dispose0,blend0) + fcTL(1/5,dispose1,blend1)
        let mut data: Vec<u8> = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |tag: &[u8; 4], payload: &[u8], data: &mut Vec<u8>| {
            data.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            data.extend_from_slice(tag);
            data.extend_from_slice(payload);
            data.extend_from_slice(&[0, 0, 0, 0]); // CRCは検証しない
        };
        let mut actl = Vec::new();
        actl.extend_from_slice(&4u32.to_be_bytes());
        actl.extend_from_slice(&3u32.to_be_bytes());
        chunk(b"acTL", &actl, &mut data);
        for (seq, dn, dd, disp, blend) in [(0u32, 1u16, 10u16, 0u8, 0u8), (1, 1, 5, 1, 1)] {
            let mut f = Vec::new();
            f.extend_from_slice(&seq.to_be_bytes());
            f.extend_from_slice(&64u32.to_be_bytes());
            f.extend_from_slice(&64u32.to_be_bytes());
            f.extend_from_slice(&0u32.to_be_bytes());
            f.extend_from_slice(&0u32.to_be_bytes());
            f.extend_from_slice(&dn.to_be_bytes());
            f.extend_from_slice(&dd.to_be_bytes());
            f.push(disp);
            f.push(blend);
            chunk(b"fcTL", &f, &mut data);
        }
        let info = parse_apng(&data).expect("apng parse");
        assert_eq!(info.num_frames, 4);
        assert_eq!(info.num_plays, 3);
        assert_eq!(info.durations_ms, vec![100.0, 200.0]);
        assert_eq!(info.dispose_ops, vec![0, 1]);
        assert_eq!(info.blend_ops, vec![0, 1]);

        let text = "JPEG XL animation, 64x64\nFrame: Full image size, duration: 100.0 ms\nFrame: 32x32 at position (16,16), duration: 200.0 ms\nLayer: 32x32 at position (16,16), duration: 0.0 ms\nAnimation length: 0.650 seconds (looping)\n";
        assert_eq!(parse_jxlinfo_durations(text), vec![100.0, 200.0]);
    }

    #[test]
    fn chroma_and_tag_verdict() {
        assert_eq!(chroma_subsampling_of("yuv420p"), "4:2:0");
        assert_eq!(chroma_subsampling_of("yuv422p10le"), "4:2:2");
        assert_eq!(chroma_subsampling_of("yuv444p"), "4:4:4");
        assert_eq!(chroma_subsampling_of("rgba"), "RGB（サブサンプリングなし）");
        assert_eq!(tag_verdict(Some("bt709"), Some("bt709")), "一致");
        assert_eq!(tag_verdict(Some("bt709"), Some("bt2020")), "不一致");
        assert_eq!(tag_verdict(Some("unknown"), Some("tv")), "不明");
        assert_eq!(tag_verdict(None, Some("tv")), "不明");
    }

    #[test]
    fn duplicate_folder_naming() {
        // 画像: ABC123 -> ABC123 jxl
        let mut s = Settings::default_for(MediaKind::Image);
        s.out_format = "jxl".into();
        s.output_mode = OutputMode::DuplicateFolder;
        let root = Path::new("/data/ABC123");
        assert_eq!(
            duplicate_output_root(root, MediaKind::Image, &s).unwrap(),
            PathBuf::from("/data/ABC123 jxl")
        );
        // 動画 mp4 H.265: ABC123 -> ABC123 mp4 H.265
        let mut v = Settings::default_for(MediaKind::Video);
        v.out_format = "mp4".into();
        v.video_codec = VideoCodecChoice::H265;
        v.output_mode = OutputMode::DuplicateFolder;
        assert_eq!(
            duplicate_output_root(root, MediaKind::Video, &v).unwrap(),
            PathBuf::from("/data/ABC123 mp4 H.265")
        );
        // Losslessは明示、自動は拡張子のみ
        v.video_codec = VideoCodecChoice::H265Lossless;
        assert_eq!(duplicate_suffix(MediaKind::Video, &v), "mp4 H.265 Lossless");
        v.video_codec = VideoCodecChoice::Auto;
        assert_eq!(duplicate_suffix(MediaKind::Video, &v), "mp4");
        v.video_codec = VideoCodecChoice::Av1;
        assert_eq!(duplicate_suffix(MediaKind::Video, &v), "mp4 AV1");
    }

    #[test]
    fn duplicate_resolve_output_structure_and_single_file() {
        let dir = std::env::temp_dir().join(format!("mc-dup-test-{}", std::process::id()));
        let root = dir.join("ABC123");
        let sub = root.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let src = sub.join("a.png");
        std::fs::write(&src, b"x").unwrap();
        let mut s = Settings::default_for(MediaKind::Image);
        s.out_format = "jxl".into();
        s.output_mode = OutputMode::DuplicateFolder;
        s.preserve_structure = true;
        let out = resolve_output_ex(
            &src,
            Some(Path::new("sub/a.png")),
            Some(&root),
            MediaKind::Image,
            &s,
        )
        .unwrap()
        .unwrap();
        assert_eq!(out, dir.join("ABC123 jxl").join("sub").join("a.jxl"));
        // 構造再現OFFでは複製先直下へ平坦に出力する
        s.set_preserve_structure(false);
        let out_flat = resolve_output_ex(
            &src,
            Some(Path::new("sub/a.png")),
            Some(&root),
            MediaKind::Image,
            &s,
        )
        .unwrap()
        .unwrap();
        assert_eq!(out_flat, dir.join("ABC123 jxl").join("a.jxl"));
        s.set_preserve_structure(true);
        // 単体ファイル（ルートなし）は親フォルダをルートとみなす
        let out2 = resolve_output_ex(&src, None, None, MediaKind::Image, &s)
            .unwrap()
            .unwrap();
        assert_eq!(out2, root.join("sub jxl").join("a.jxl"));
        // 既存の複製先フォルダへはマージ（同名は衝突ポリシー）
        std::fs::create_dir_all(dir.join("ABC123 jxl").join("sub")).unwrap();
        std::fs::write(dir.join("ABC123 jxl").join("sub").join("a.jxl"), b"old").unwrap();
        let out3 = resolve_output_ex(
            &src,
            Some(Path::new("sub/a.png")),
            Some(&root),
            MediaKind::Image,
            &s,
        )
        .unwrap()
        .unwrap();
        assert!(out3.to_string_lossy().contains("(1)"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn structure_copy_checkbox_transitions() {
        let mut s = Settings::default_for(MediaKind::Image);
        // 初期: 構造ON・対象外OFF
        assert!(s.preserve_structure && !s.copy_non_targets);
        // 対象外ON → 構造も自動ON
        s.set_preserve_structure(false);
        assert!(!s.preserve_structure && !s.copy_non_targets);
        s.set_copy_non_targets(true);
        assert!(s.preserve_structure && s.copy_non_targets);
        // 構造OFF → 対象外も自動OFF（保持・復帰ではない）
        s.set_preserve_structure(false);
        assert!(!s.preserve_structure && !s.copy_non_targets);
        s.set_preserve_structure(true);
        assert!(s.preserve_structure && !s.copy_non_targets);
        // 対象外単体OFFでは構造はそのまま
        s.set_copy_non_targets(true);
        s.set_copy_non_targets(false);
        assert!(s.preserve_structure && !s.copy_non_targets);
        // 構造単体ON/OFFが常時可能
        s.set_preserve_structure(false);
        assert!(!s.preserve_structure);
        s.set_preserve_structure(true);
        assert!(s.preserve_structure);
    }

    #[test]
    fn replicate_non_targets_copies_and_skips_converted() {
        let dir = std::env::temp_dir().join(format!("mc-rep-test-{}", std::process::id()));
        let root = dir.join("ABC123");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::create_dir_all(root.join("empty")).unwrap();
        std::fs::write(root.join("a.png"), b"img").unwrap();
        std::fs::write(root.join("memo.txt"), b"hello").unwrap();
        std::fs::write(root.join("sub").join("note.md"), b"# note").unwrap();
        std::fs::write(root.join("sub").join("b.png"), b"img2").unwrap();
        let dup = dir.join("ABC123 jxl");
        let converted: HashSet<PathBuf> = [PathBuf::from("a.png"), PathBuf::from("sub/b.png")]
            .into_iter()
            .collect();
        let cancel = AtomicBool::new(false);
        let records = replicate_non_targets(
            &root,
            &dup,
            true,
            Collision::Rename,
            &converted,
            &cancel,
        );
        assert_eq!(records.len(), 2);
        assert!(records.iter().all(|r| r.hash_match && r.note.is_empty()));
        assert_eq!(std::fs::read(dup.join("memo.txt")).unwrap(), b"hello");
        assert_eq!(std::fs::read(dup.join("sub").join("note.md")).unwrap(), b"# note");
        assert!(dup.join("empty").is_dir(), "空フォルダも再現");
        assert!(!dup.join("a.png").exists(), "変換対象はコピーしない");
        // recursive=false ならサブフォルダ内は対象外
        let dup2 = dir.join("ABC123 png");
        let records2 = replicate_non_targets(
            &root,
            &dup2,
            false,
            Collision::Rename,
            &converted,
            &cancel,
        );
        assert_eq!(records2.len(), 1);
        assert!(!dup2.join("sub").exists());
        std::fs::remove_dir_all(&dir).ok();
    }
}
