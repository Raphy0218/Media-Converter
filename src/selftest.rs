//! 合成素材による自己テスト（--selftest <dir>）。
//! 実エンジンで変換し、結果をJSONで出す。素材はすべて合成（著作権問題なし）。
use crate::core::*;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Serialize)]
pub struct CaseResult {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

fn run(engine: &Engine, args: &[&str]) -> Result<(), String> {
    let cancel = Arc::new(AtomicBool::new(false));
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let r = run_ffmpeg(engine, &args, None, &cancel, &|_, _| {});
    if r.success {
        Ok(())
    } else {
        Err(r.stderr_tail.lines().last().unwrap_or("ffmpeg失敗").to_string())
    }
}

fn conv(
    engine: &Engine,
    input: &Path,
    output: &Path,
    kind: MediaKind,
    settings: &Settings,
    allow: bool,
) -> Report {
    let cancel = Arc::new(AtomicBool::new(false));
    convert(engine, input, output, kind, settings, allow, &cancel, &|_, _| {})
}

/// JPEGにEXIF APP1セグメントを挿入する（合成素材用）
fn insert_exif(src: &Path, dst: &Path) -> Result<(), String> {
    let data = std::fs::read(src).map_err(|e| e.to_string())?;
    if data.len() < 2 || data[0] != 0xFF || data[1] != 0xD8 {
        return Err("JPEGではありません".into());
    }
    let entries: [(u16, &str); 4] = [
        (271, "TestMake\0"),
        (272, "TestModel X\0"),
        (306, "2026:12:23 23:00:00\0"),
        (315, "Raphy Test\0"),
    ];
    // TIFF: header(8) + IFD(count2 + entries*12 + next4) + 文字列データ
    let ifd_size = 2 + entries.len() * 12 + 4;
    let data_start = 8 + ifd_size;
    let mut tiff: Vec<u8> = Vec::new();
    tiff.extend_from_slice(b"II*\0");
    tiff.extend_from_slice(&8u32.to_le_bytes());
    tiff.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    let mut offset = data_start;
    let mut strings: Vec<u8> = Vec::new();
    for (tag, val) in &entries {
        tiff.extend_from_slice(&tag.to_le_bytes());
        tiff.extend_from_slice(&2u16.to_le_bytes()); // ASCII
        tiff.extend_from_slice(&(val.len() as u32).to_le_bytes());
        if val.len() <= 4 {
            let mut v = [0u8; 4];
            v[..val.len()].copy_from_slice(val.as_bytes());
            tiff.extend_from_slice(&v);
        } else {
            tiff.extend_from_slice(&(offset as u32).to_le_bytes());
            strings.extend_from_slice(val.as_bytes());
            offset += val.len();
            if offset % 2 == 1 {
                strings.push(0);
                offset += 1;
            }
        }
    }
    tiff.extend_from_slice(&0u32.to_le_bytes());
    tiff.extend_from_slice(&strings);
    let mut app1: Vec<u8> = Vec::new();
    app1.extend_from_slice(&[0xFF, 0xE1]);
    let seg_len = (2 + 6 + tiff.len()) as u16;
    app1.extend_from_slice(&seg_len.to_be_bytes());
    app1.extend_from_slice(b"Exif\0\0");
    app1.extend_from_slice(&tiff);
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(&data[..2]);
    out.extend_from_slice(&app1);
    out.extend_from_slice(&data[2..]);
    std::fs::write(dst, out).map_err(|e| e.to_string())
}

/// 合成APNGを生成する（4フレーム、表示時間ばらばら、ループ3回、
/// 半透明ブレンドOVER、dispose BACKGROUND/PREVIOUS、部分矩形フレーム含む）
fn make_apng(path: &Path) -> Result<(), String> {
    fn chunk(out: &mut Vec<u8>, tag: &[u8; 4], payload: &[u8]) {
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(tag);
        out.extend_from_slice(payload);
        // CRC32（PNG多項式）
        let mut crc: u32 = 0xFFFF_FFFF;
        for &b in tag.iter().chain(payload.iter()) {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        out.extend_from_slice(&(crc ^ 0xFFFF_FFFF).to_be_bytes());
    }
    fn idat_payloads(img: &image::RgbaImage) -> Result<Vec<Vec<u8>>, String> {
        let mut buf: Vec<u8> = Vec::new();
        img.write_to(
            &mut std::io::Cursor::new(&mut buf),
            image::ImageFormat::Png,
        )
        .map_err(|e| e.to_string())?;
        let mut payloads = Vec::new();
        let mut pos = 8usize;
        while pos + 8 <= buf.len() {
            let size =
                u32::from_be_bytes(buf[pos..pos + 4].try_into().unwrap()) as usize;
            if &buf[pos + 4..pos + 8] == b"IDAT" {
                payloads.push(buf[pos + 8..pos + 8 + size].to_vec());
            }
            pos += 12 + size;
        }
        Ok(payloads)
    }
    let mut f0 = image::RgbaImage::new(64, 64);
    for (x, y, px) in f0.enumerate_pixels_mut() {
        *px = image::Rgba([(x * 4) as u8, (y * 4) as u8, 128, 255]);
    }
    let f1 = image::RgbaImage::from_pixel(32, 32, image::Rgba([255, 0, 0, 128]));
    let f2 = image::RgbaImage::from_pixel(64, 64, image::Rgba([0, 255, 0, 64]));
    let f3 = image::RgbaImage::from_pixel(16, 16, image::Rgba([0, 0, 255, 255]));
    // (画像, x, y, delay_num, delay_den, dispose_op, blend_op)
    let frames: Vec<(&image::RgbaImage, u32, u32, u16, u16, u8, u8)> = vec![
        (&f0, 0, 0, 1, 10, 0, 0),
        (&f1, 16, 16, 1, 5, 1, 1),
        (&f2, 0, 0, 3, 10, 2, 1),
        (&f3, 8, 40, 1, 20, 0, 0),
    ];
    let mut out: Vec<u8> = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&64u32.to_be_bytes());
    ihdr.extend_from_slice(&64u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    let mut actl = Vec::new();
    actl.extend_from_slice(&(frames.len() as u32).to_be_bytes());
    actl.extend_from_slice(&3u32.to_be_bytes()); // ループ3回
    chunk(&mut out, b"acTL", &actl);
    let mut seq: u32 = 0;
    for (i, (img, x, y, dn, dd, disp, blend)) in frames.iter().enumerate() {
        let mut fctl = Vec::new();
        fctl.extend_from_slice(&seq.to_be_bytes());
        seq += 1;
        fctl.extend_from_slice(&img.width().to_be_bytes());
        fctl.extend_from_slice(&img.height().to_be_bytes());
        fctl.extend_from_slice(&x.to_be_bytes());
        fctl.extend_from_slice(&y.to_be_bytes());
        fctl.extend_from_slice(&dn.to_be_bytes());
        fctl.extend_from_slice(&dd.to_be_bytes());
        fctl.push(*disp);
        fctl.push(*blend);
        chunk(&mut out, b"fcTL", &fctl);
        for payload in idat_payloads(img)? {
            if i == 0 {
                chunk(&mut out, b"IDAT", &payload);
            } else {
                let mut fdat = seq.to_be_bytes().to_vec();
                seq += 1;
                fdat.extend_from_slice(&payload);
                chunk(&mut out, b"fdAT", &fdat);
            }
        }
    }
    chunk(&mut out, b"IEND", &[]);
    std::fs::write(path, out).map_err(|e| e.to_string())
}

pub fn selftest(engine: &Engine, dir: &Path) -> (Vec<CaseResult>, bool) {
    let mut results: Vec<CaseResult> = Vec::new();
    let mut case = |name: &str, r: Result<String, String>| {
        match r {
            Ok(detail) => results.push(CaseResult {
                name: name.into(),
                ok: true,
                detail,
            }),
            Err(detail) => results.push(CaseResult {
                name: name.into(),
                ok: false,
                detail,
            }),
        }
    };
    let work = dir.join("日本語 フォルダ");
    let _ = std::fs::create_dir_all(&work);
    let p = |n: &str| work.join(n);

    // --- 素材生成 ---
    let gen = (|| -> Result<(), String> {
        // 透過PNG（赤・半透明の円風グラデーション代わりに単色＋透明部）
        let mut img = image::RgbaImage::new(64, 64);
        for (x, y, px) in img.enumerate_pixels_mut() {
            *px = if x < 32 {
                image::Rgba([255, 0, 0, 128])
            } else {
                image::Rgba([(x * 4) as u8, (y * 4) as u8, 128, 255])
            };
        }
        img.save(p("透過.png")).map_err(|e| e.to_string())?;
        // 不透明グラデーションPNG
        let mut img2 = image::RgbImage::new(64, 64);
        for (x, y, px) in img2.enumerate_pixels_mut() {
            *px = image::Rgb([(x * 4) as u8, (y * 4) as u8, ((x + y) * 2) as u8]);
        }
        img2.save(p("grad.png")).map_err(|e| e.to_string())?;
        // 16bit PNG
        let img16: image::ImageBuffer<image::Rgba<u16>, Vec<u16>> =
            image::ImageBuffer::from_fn(32, 32, |x, y| {
                image::Rgba([(x * 2000) as u16, (y * 2000) as u16, 30000, 65535])
            });
        img16.save(p("deep16.png")).map_err(|e| e.to_string())?;
        // JPG（ffmpegで生成）
        run(
            engine,
            &[
                "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i",
                "gradients=s=64x64", "-frames:v", "1", "-q:v", "2",
                &p("photo.jpg").to_string_lossy(),
            ],
        )?;
        // EXIF入りJPEG（photo.jpgへAPP1挿入）
        insert_exif(&p("photo.jpg"), &p("exif.jpg"))?;
        // アニメーションGIF
        run(
            engine,
            &[
                "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i",
                "testsrc2=s=64x64:r=10:d=1", "-c:v", "gif",
                &p("anim.gif").to_string_lossy(),
            ],
        )?;
        // 字幕
        std::fs::write(
            p("sub.srt"),
            "1\n00:00:00,000 --> 00:00:01,500\nHello subtitle\n",
        )
        .map_err(|e| e.to_string())?;
        // MKV H.264 + AAC x2 + 字幕
        run(
            engine,
            &[
                "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i",
                "testsrc2=s=320x240:r=30:d=2", "-f", "lavfi", "-i",
                "sine=frequency=440:d=2", "-f", "lavfi", "-i",
                "sine=frequency=880:d=2", "-i", &p("sub.srt").to_string_lossy(),
                "-map", "0:v", "-map", "1:a", "-map", "2:a", "-map", "3:s",
                "-c:v", "libx264", "-preset", "ultrafast", "-crf", "18",
                "-pix_fmt", "yuv420p", "-c:a", "aac", "-c:s", "srt",
                &p("in.mkv").to_string_lossy(),
            ],
        )?;
        // MP4 H.264（字幕なし、コーデック変換の起点）
        run(
            engine,
            &[
                "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i",
                "testsrc2=s=320x240:r=30:d=2", "-f", "lavfi", "-i",
                "sine=frequency=440:d=2", "-map", "0:v", "-map", "1:a",
                "-c:v", "libx264", "-preset", "ultrafast", "-crf", "18",
                "-pix_fmt", "yuv420p", "-c:a", "aac",
                &p("h264.mp4").to_string_lossy(),
            ],
        )?;
        // 合成APNG（表示時間・ループ・ブレンド・dispose含む）
        make_apng(&p("anim.apng"))?;
        // FLAC音声MKV（可逆音声→ALAC検証用）
        run(
            engine,
            &[
                "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i",
                "testsrc2=s=320x240:r=30:d=1", "-f", "lavfi", "-i",
                "sine=frequency=440:d=1", "-map", "0:v", "-map", "1:a",
                "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
                "-c:a", "flac",
                &p("flac.mkv").to_string_lossy(),
            ],
        )?;
        // Opus音声MKV（非可逆音声→ALAC表示判定用）
        run(
            engine,
            &[
                "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i",
                "testsrc2=s=320x240:r=30:d=1", "-f", "lavfi", "-i",
                "sine=frequency=440:d=1", "-map", "0:v", "-map", "1:a",
                "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
                "-c:a", "libopus",
                &p("opus.mkv").to_string_lossy(),
            ],
        )?;
        Ok(())
    })();
    if let Err(e) = gen {
        case("素材生成", Err(e));
        return (results, false);
    }
    case("素材生成（日本語パス）", Ok(work.to_string_lossy().into()));

    let src_hashes: Vec<(PathBuf, String)> = [
        "透過.png", "grad.png", "deep16.png", "photo.jpg", "exif.jpg", "anim.gif", "in.mkv", "h264.mp4",
    ]
    .iter()
    .filter_map(|n| sha256_file(&p(n)).ok().map(|h| (p(n), h)))
    .collect();

    let img_settings = |fmt: &str| {
        let mut s = Settings::default_for(MediaKind::Image);
        s.out_format = fmt.into();
        s
    };
    let vid_settings = |fmt: &str, codec: VideoCodecChoice| {
        let mut s = Settings::default_for(MediaKind::Video);
        s.out_format = fmt.into();
        s.video_codec = codec;
        s
    };

    // --- 画像 ---
    case("JPG→PNG 画素保持", {
        let r = conv(engine, &p("photo.jpg"), &p("photo.png"), MediaKind::Image, &img_settings("png"), true);
        if r.error.is_none() && r.result == "VERIFIED PIXEL MATCH" {
            Ok(r.result)
        } else {
            Err(format!("{} {:?}", r.result, r.error))
        }
    });
    case("PNG→WebP Lossless 画素一致", {
        let r = conv(engine, &p("透過.png"), &p("透過.webp"), MediaKind::Image, &img_settings("webp"), true);
        if r.error.is_none() && r.result == "VERIFIED PIXEL MATCH" {
            Ok(r.result)
        } else {
            Err(format!("{} {:?} lost={:?}", r.result, r.error, r.lost))
        }
    });
    case("透過PNG→JPG 許可なしでは実行されない", {
        let out = p("no-permit.jpg");
        let _ = std::fs::remove_file(&out);
        let r = conv(engine, &p("透過.png"), &out, MediaKind::Image, &img_settings("jpg"), false);
        if r.result == "NOT EXECUTED" && !out.exists() {
            Ok(format!("判定={:?}", r.predicted_losses))
        } else {
            Err(format!("{} exists={}", r.result, out.exists()))
        }
    });
    case("透過PNG→JPG 許可後に実行（ALPHA-LOSS）", {
        let r = conv(engine, &p("透過.png"), &p("透過.jpg"), MediaKind::Image, &img_settings("jpg"), true);
        if r.error.is_none()
            && r.predicted_losses.contains(&"ALPHA-LOSS".to_string())
            && r.result == "COMPLETED WITH LOSS"
        {
            Ok(r.result)
        } else {
            Err(format!("{} {:?}", r.result, r.error))
        }
    });
    case("PNG→JXL Lossless", {
        let r = conv(engine, &p("grad.png"), &p("grad.jxl"), MediaKind::Image, &img_settings("jxl"), true);
        if r.error.is_none() && p("grad.jxl").exists() {
            Ok(format!("{} kept={:?}", r.result, r.kept))
        } else {
            Err(format!("{} {:?}", r.result, r.error))
        }
    });
    case("JPEG(EXIF入り)→JXL Recompression 画素一致・元JPEG復元・サイズ比較", {
        let r = conv(engine, &p("exif.jpg"), &p("exif.jxl"), MediaKind::Image, &img_settings("jxl"), false);
        if r.error.is_none()
            && r.method.contains("JPEG Recompression")
            && r.pixel_match == Some(true)
            && r.original_restored == Some(true)
            && r.result == "VERIFIED LOSSLESS"
            && !r.size_comparison.is_empty()
        {
            Ok(format!("{} サイズ {} kept={:?}", r.result, r.size_comparison, r.kept))
        } else {
            Err(format!(
                "{} {:?} method={} pixel={:?} restored={:?} size={}",
                r.result, r.error, r.method, r.pixel_match, r.original_restored, r.size_comparison
            ))
        }
    });
    case("JXL→JPEG 復元（元JPEGとバイト一致）", {
        let r = conv(engine, &p("exif.jxl"), &p("exif-restored.jpg"), MediaKind::Image, &img_settings("jpg"), false);
        let same = sha256_file(&p("exif.jpg")).ok() == sha256_file(&p("exif-restored.jpg")).ok()
            && sha256_file(&p("exif.jpg")).is_ok();
        if r.error.is_none() && same && r.method.contains("JPEG復元") {
            Ok(format!("{} サイズ {}", r.result, r.size_comparison))
        } else {
            Err(format!("{} {:?} same={same} method={}", r.result, r.error, r.method))
        }
    });
    case("JPEG→JXL 通常Lossless明示選択（方式区別・容量表示）", {
        let mut s = img_settings("jxl");
        s.jxl_method = JxlMethod::Lossless;
        let r = conv(engine, &p("exif.jpg"), &p("exif-normal.jxl"), MediaKind::Image, &s, true);
        if r.error.is_none()
            && r.method.contains("通常JXL Lossless")
            && r.original_restored.is_none()
            && !r.size_comparison.is_empty()
        {
            Ok(format!(
                "{} サイズ {} delta={} ({:.1}%)",
                r.result, r.size_comparison, r.size_delta, r.size_delta_percent
            ))
        } else {
            Err(format!("{} {:?} method={}", r.result, r.error, r.method))
        }
    });
    case("cjxl不在時はブロック、通常方式明示で実行", {
        let mut no_tools = engine.clone();
        no_tools.cjxl = None;
        no_tools.djxl = None;
        no_tools.jxlinfo = None;
        let out = p("blocked.jxl");
        let _ = std::fs::remove_file(&out);
        let a = analyze(&no_tools, &p("exif.jpg"), MediaKind::Image, &img_settings("jxl"));
        let r = conv(&no_tools, &p("exif.jpg"), &out, MediaKind::Image, &img_settings("jxl"), true);
        let blocked_ok = a.blocked.is_some() && r.result == "NOT EXECUTED" && !out.exists();
        let mut s = img_settings("jxl");
        s.jxl_method = JxlMethod::Lossless;
        let r2 = conv(&no_tools, &p("exif.jpg"), &p("explicit-normal.jxl"), MediaKind::Image, &s, true);
        if blocked_ok && r2.error.is_none() {
            Ok(format!("blocked={:?} 明示実行={}", a.blocked, r2.result))
        } else {
            Err(format!(
                "blocked={:?} r={} exists={} r2={} {:?}",
                a.blocked, r.result, out.exists(), r2.result, r2.error
            ))
        }
    });
    case("JPEG→JPEG 同一形式コピー（再エンコードなし）", {
        let r = conv(engine, &p("exif.jpg"), &p("exif-copy.jpg"), MediaKind::Image, &img_settings("jpg"), false);
        let same = sha256_file(&p("exif.jpg")).ok() == sha256_file(&p("exif-copy.jpg")).ok();
        if r.error.is_none() && same && r.result == "VERIFIED LOSSLESS" && r.size_delta == 0 {
            Ok(format!("{} サイズ {}", r.result, r.size_comparison))
        } else {
            Err(format!("{} {:?} same={same}", r.result, r.error))
        }
    });
    case("GIFアニメ→JXL 全フレーム保持（cjxl）", {
        let r = conv(engine, &p("anim.gif"), &p("anim.jxl"), MediaKind::Image, &img_settings("jxl"), true);
        if r.error.is_none() && r.kept.iter().any(|k| k.contains("フレーム数 10")) {
            Ok(format!("{} サイズ {} kept={:?}", r.result, r.size_comparison, r.kept))
        } else {
            Err(format!("{} {:?} kept={:?} lost={:?}", r.result, r.error, r.kept, r.lost))
        }
    });
    case("APNGアニメ→JXL 実測（フレーム・表示時間・ループ・アルファ・ブレンド・画素）", {
        let r = conv(engine, &p("anim.apng"), &p("anim-apng.jxl"), MediaKind::Image, &img_settings("jxl"), true);
        let detail = |item: &str| {
            r.verification_details
                .iter()
                .find(|d| d.item.contains(item))
                .map(|d| format!("{}: {}→{} [{}]", d.item, d.input, d.output, d.verdict))
        };
        let frames_ok = detail("全フレーム保持")
            .map(|d| d.contains("[一致]"))
            .unwrap_or(false);
        let durations_ok = detail("フレーム表示時間")
            .map(|d| d.contains("[一致]"))
            .unwrap_or(false);
        // ループ回数は実測で保持されない（3回→無限）ことを不一致として記録するのが正しい挙動。
        // 保持されるようになった場合も一致として記録されれば合格とする。
        let loop_recorded = detail("ループ回数").is_some();
        let alpha_ok = detail("アルファ")
            .map(|d| d.contains("[一致]"))
            .unwrap_or(false);
        let blend_recorded = detail("ブレンド").is_some();
        let pixel_recorded = detail("全フレーム画素比較").is_some();
        if r.error.is_none()
            && frames_ok
            && durations_ok
            && loop_recorded
            && alpha_ok
            && blend_recorded
            && pixel_recorded
        {
            Ok(format!(
                "{} サイズ {} | {} | {} | {} | {} | {} | {}",
                r.result,
                r.size_comparison,
                detail("全フレーム保持").unwrap_or_default(),
                detail("フレーム表示時間").unwrap_or_default(),
                detail("ループ回数").unwrap_or_default(),
                detail("アルファ").unwrap_or_default(),
                detail("ブレンド").unwrap_or_default(),
                detail("全フレーム画素比較").unwrap_or_default(),
            ))
        } else {
            Err(format!(
                "{} {:?} frames={frames_ok} durations={durations_ok} loop={loop_recorded} alpha={alpha_ok} blend={blend_recorded} pixel={pixel_recorded} details={:?}",
                r.result, r.error, r.verification_details
            ))
        }
    });
    case("PNG→AVIF（損失警告付き）", {
        let a = analyze(engine, &p("grad.png"), MediaKind::Image, &img_settings("avif"));
        let r = conv(engine, &p("grad.png"), &p("grad.avif"), MediaKind::Image, &img_settings("avif"), true);
        if r.error.is_none() && a.needs_permission && p("grad.avif").exists() {
            Ok(format!("{} 判定={:?}", r.result, a.losses))
        } else {
            Err(format!("{} {:?} needs={}", r.result, r.error, a.needs_permission))
        }
    });
    case("GIFアニメ→WebP フレーム保持", {
        let r = conv(engine, &p("anim.gif"), &p("anim.webp"), MediaKind::Image, &img_settings("webp"), true);
        let frames = probe(engine, &p("anim.webp"), true)
            .ok()
            .and_then(|pr| pr.video().and_then(|v| v.nb_frames));
        if r.error.is_none() && frames == Some(10) {
            Ok(format!("{} frames=10", r.result))
        } else {
            Err(format!("{} {:?} frames={:?}", r.result, r.error, frames))
        }
    });
    case("GIFアニメ→PNG FRAME-LOSS警告", {
        let a = analyze(engine, &p("anim.gif"), MediaKind::Image, &img_settings("png"));
        if a.losses.contains(&"FRAME-LOSS".to_string()) && a.needs_permission {
            Ok(format!("{:?}", a.losses))
        } else {
            Err(format!("{:?}", a.losses))
        }
    });
    case("16bit PNG→WebP ビット深度警告", {
        let a = analyze(engine, &p("deep16.png"), MediaKind::Image, &img_settings("webp"));
        if a.losses.contains(&"BIT-DEPTH-LOSS".to_string()) {
            Ok(format!("{:?}", a.losses))
        } else {
            Err(format!("{:?}", a.losses))
        }
    });
    case("16bit PNG→TIFF 画素保持", {
        let r = conv(engine, &p("deep16.png"), &p("deep16.tiff"), MediaKind::Image, &img_settings("tiff"), true);
        if r.error.is_none() && r.result == "VERIFIED PIXEL MATCH" {
            Ok(r.result)
        } else {
            Err(format!("{} {:?} lost={:?}", r.result, r.error, r.lost))
        }
    });
    case("RAW/SVG/PSDは別カテゴリで非対応表示", {
        let mut ok = true;
        let mut details = Vec::new();
        for name in ["x.cr2", "x.svg", "x.psd"] {
            std::fs::write(p(name), b"dummy").ok();
            let a = analyze(engine, &p(name), MediaKind::Image, &img_settings("png"));
            details.push(format!("{name}:{}", a.unsupported.is_some()));
            ok &= a.unsupported.is_some();
        }
        if ok {
            Ok(details.join(" "))
        } else {
            Err(details.join(" "))
        }
    });

    // --- 動画 ---
    case("MKV/H.264+字幕→MP4 Remux＋字幕警告", {
        let a = analyze(engine, &p("in.mkv"), MediaKind::Video, &vid_settings("mp4", VideoCodecChoice::Auto));
        let r = conv(engine, &p("in.mkv"), &p("remux.mp4"), MediaKind::Video, &vid_settings("mp4", VideoCodecChoice::Auto), true);
        let pr = probe(engine, &p("remux.mp4"), false).ok();
        let (aud, sub, codec) = pr
            .as_ref()
            .map(|x| {
                (
                    x.audios().len(),
                    x.subtitles().len(),
                    x.video().map(|v| v.codec_name.clone()).unwrap_or_default(),
                )
            })
            .unwrap_or_default();
        if r.error.is_none()
            && a.losses.contains(&"REMUX".to_string())
            && a.losses.contains(&"METADATA-LOSS".to_string())
            && codec == "h264"
            && aud == 2
            && sub == 1
        {
            Ok(format!("{} 音声{aud} 字幕{sub} kept={:?}", r.result, r.kept))
        } else {
            Err(format!(
                "{} {:?} 判定={:?} codec={codec} aud={aud} sub={sub}",
                r.result, r.error, a.losses
            ))
        }
    });
    // MP4コーデック変換（追加依頼の本丸）
    let mut h265_out = p("h265.mp4");
    case("MP4 H.264→H.265（許可ゲート付き）", {
        let out = p("no-permit-h265.mp4");
        let _ = std::fs::remove_file(&out);
        let r0 = conv(engine, &p("h264.mp4"), &out, MediaKind::Video, &vid_settings("mp4", VideoCodecChoice::H265), false);
        if r0.result != "NOT EXECUTED" || out.exists() {
            Err("許可なしで実行された".into())
        } else {
        let r = conv(engine, &p("h264.mp4"), &h265_out, MediaKind::Video, &vid_settings("mp4", VideoCodecChoice::H265), true);
        let codec = probe(engine, &h265_out, false)
            .ok()
            .and_then(|pr| pr.video().map(|v| v.codec_name.clone()));
        if r.error.is_none() && codec.as_deref() == Some("hevc") {
            Ok(format!("{} codec=hevc", r.result))
        } else {
            Err(format!("{} {:?} codec={:?}", r.result, r.error, codec))
        }
        }
    });
    case("MP4 H.264→H.265 Lossless 画素完全一致・音声コピー・サイズ比較", {
        let out = p("hevc-lossless.mp4");
        let a = analyze(engine, &p("h264.mp4"), MediaKind::Video, &vid_settings("mp4", VideoCodecChoice::H265Lossless));
        let r = conv(engine, &p("h264.mp4"), &out, MediaKind::Video, &vid_settings("mp4", VideoCodecChoice::H265Lossless), false);
        let codec = probe(engine, &out, false)
            .ok()
            .and_then(|pr| pr.video().map(|v| v.codec_name.clone()));
        let detail_items: Vec<&str> = r
            .verification_details
            .iter()
            .map(|d| d.item.as_str())
            .collect();
        let details_ok = [
            "フレーム数・順序",
            "画素データ",
            "ピクセルフォーマット",
            "ビット深度",
            "クロマサブサンプリング",
            "色空間（primaries）",
            "色範囲（range）",
            "字幕トラック",
            "メタデータ完全一致",
        ]
        .iter()
        .all(|item| detail_items.iter().any(|d| d.contains(item)));
        let frame_detail_ok = r
            .verification_details
            .iter()
            .any(|d| d.item.contains("フレーム数") && d.verdict == "一致");
        if r.error.is_none()
            && codec.as_deref() == Some("hevc")
            && r.pixel_match == Some(true)
            && r.result == "VERIFIED LOSSLESS"
            && !a.needs_permission
            && !r.size_comparison.is_empty()
            && details_ok
            && frame_detail_ok
        {
            Ok(format!(
                "{} サイズ {} details={:?}",
                r.result, r.size_comparison, r.verification_details
            ))
        } else {
            Err(format!(
                "{} {:?} codec={:?} pixel={:?} needs={} size={}",
                r.result, r.error, codec, r.pixel_match, a.needs_permission, r.size_comparison
            ))
        }
    });
    case("MP4 H.264→AV1 Lossless 画素完全一致", {
        let out = p("av1-lossless.mp4");
        let r = conv(engine, &p("h264.mp4"), &out, MediaKind::Video, &vid_settings("mp4", VideoCodecChoice::Av1Lossless), false);
        if r.error.is_none() && r.pixel_match == Some(true) && r.result == "VERIFIED LOSSLESS" {
            Ok(format!("{} サイズ {}", r.result, r.size_comparison))
        } else {
            Err(format!("{} {:?} pixel={:?}", r.result, r.error, r.pixel_match))
        }
    });
    let mut av1_out = p("av1.mp4");
    case("MP4 H.264→AV1", {
        let r = conv(engine, &p("h264.mp4"), &av1_out, MediaKind::Video, &vid_settings("mp4", VideoCodecChoice::Av1), true);
        let codec = probe(engine, &av1_out, false)
            .ok()
            .and_then(|pr| pr.video().map(|v| v.codec_name.clone()));
        if r.error.is_none() && codec.as_deref() == Some("av1") {
            Ok(format!("{} codec=av1", r.result))
        } else {
            Err(format!("{} {:?} codec={:?}", r.result, r.error, codec))
        }
    });
    case("MP4 H.265→H.264", {
        let out = p("back-h264.mp4");
        let r = conv(engine, &h265_out, &out, MediaKind::Video, &vid_settings("mp4", VideoCodecChoice::H264), true);
        let codec = probe(engine, &out, false)
            .ok()
            .and_then(|pr| pr.video().map(|v| v.codec_name.clone()));
        if r.error.is_none() && codec.as_deref() == Some("h264") {
            Ok(format!("{} codec=h264", r.result))
        } else {
            Err(format!("{} {:?} codec={:?}", r.result, r.error, codec))
        }
    });
    case("MP4 AV1→H.264", {
        let out = p("av1-to-h264.mp4");
        let r = conv(engine, &av1_out, &out, MediaKind::Video, &vid_settings("mp4", VideoCodecChoice::H264), true);
        let codec = probe(engine, &out, false)
            .ok()
            .and_then(|pr| pr.video().map(|v| v.codec_name.clone()));
        if r.error.is_none() && codec.as_deref() == Some("h264") {
            Ok(format!("{} codec=h264", r.result))
        } else {
            Err(format!("{} {:?} codec={:?}", r.result, r.error, codec))
        }
    });
    case("MP4 H.264→MKV 自動はRemux（許可不要）", {
        let out = p("remux.mkv");
        let r = conv(engine, &p("h264.mp4"), &out, MediaKind::Video, &vid_settings("mkv", VideoCodecChoice::Auto), false);
        if r.error.is_none() && r.result == "VERIFIED REMUX" {
            Ok(r.result)
        } else {
            Err(format!("{} {:?} kept={:?} unverified={:?}", r.result, r.error, r.kept, r.unverified))
        }
    });
    case("WebM+H.264指定は実行前に非対応", {
        let a = analyze(engine, &p("h264.mp4"), MediaKind::Video, &vid_settings("webm", VideoCodecChoice::H264));
        if a.unsupported.is_some() {
            Ok(a.unsupported.unwrap())
        } else {
            Err("非対応にならなかった".into())
        }
    });

    case("FLAC音声→MP4 ALAC可逆変換・サンプル一致", {
        let out = p("flac-alac.mp4");
        let a = analyze(engine, &p("flac.mkv"), MediaKind::Video, &vid_settings("mp4", VideoCodecChoice::Auto));
        let r = conv(engine, &p("flac.mkv"), &out, MediaKind::Video, &vid_settings("mp4", VideoCodecChoice::Auto), false);
        let codec = probe(engine, &out, false)
            .ok()
            .and_then(|pr| pr.audios().first().map(|x| x.codec_name.clone()));
        let sample_ok = r.verification_details.iter().any(|d| {
            d.item.contains("音声トラック1サンプル") && d.verdict == "一致"
        });
        if r.error.is_none()
            && codec.as_deref() == Some("alac")
            && a.method.contains("ALAC可逆")
            && sample_ok
        {
            Ok(format!(
                "{} method={} サイズ {} details={:?}",
                r.result, r.method, r.size_comparison, r.verification_details
            ))
        } else {
            Err(format!(
                "{} {:?} codec={:?} method={} sample_ok={sample_ok} details={:?}",
                r.result, r.error, codec, r.method, r.verification_details
            ))
        }
    });
    case("Opus音声→MP4 ALAC（非可逆音源からの再符号化と表示）", {
        let out = p("opus-alac.mp4");
        let a = analyze(engine, &p("opus.mkv"), MediaKind::Video, &vid_settings("mp4", VideoCodecChoice::Auto));
        let r = conv(engine, &p("opus.mkv"), &out, MediaKind::Video, &vid_settings("mp4", VideoCodecChoice::Auto), true);
        let codec = probe(engine, &out, false)
            .ok()
            .and_then(|pr| pr.audios().first().map(|x| x.codec_name.clone()));
        let label_ok = a.method.contains("非可逆音源からの再符号化")
            && !a.method.contains("ALAC可逆")
            && a.dims.iter().any(|d| d.after.contains("可逆変換ではありません"));
        let detail_ok = r.verification_details.iter().any(|d| {
            d.item.contains("音声トラック1サンプル")
                && d.output.contains("非可逆音源からの再符号化")
        });
        if r.error.is_none() && codec.as_deref() == Some("alac") && label_ok && detail_ok {
            Ok(format!(
                "{} method={} サイズ {} details={:?}",
                r.result, r.method, r.size_comparison, r.verification_details
            ))
        } else {
            Err(format!(
                "{} {:?} codec={:?} method={} label_ok={label_ok} detail_ok={detail_ok} details={:?}",
                r.result, r.error, codec, r.method, r.verification_details
            ))
        }
    });
    case("AAC音声→MP4はALAC化せずStream Copy優先", {
        let a = analyze(engine, &p("in.mkv"), MediaKind::Video, &vid_settings("mp4", VideoCodecChoice::Auto));
        if a.plan.audio_actions.iter().all(|x| *x == AudioAction::Copy)
            && a.dims.iter().any(|d| d.after.contains("Stream Copy"))
        {
            Ok(format!("method={} actions={:?}", a.method, a.plan.audio_actions))
        } else {
            Err(format!("method={} actions={:?}", a.method, a.plan.audio_actions))
        }
    });

    // --- 安全性 ---
    case("壊れたファイル混在でも他は継続", {
        std::fs::write(p("broken.png"), b"not an image").ok();
        let r1 = conv(engine, &p("broken.png"), &p("broken-out.png"), MediaKind::Image, &img_settings("webp"), true);
        let r2 = conv(engine, &p("grad.png"), &p("grad2.webp"), MediaKind::Image, &img_settings("webp"), true);
        if r1.error.is_some() && r2.error.is_none() {
            Ok(format!("壊れた方={:?} 正常な方={}", r1.error, r2.result))
        } else {
            Err(format!("r1={:?} r2={:?}", r1.error, r2.error))
        }
    });
    case("キャンセル時に正式ファイルが残らない", {
        // 長めのAV1変換を途中でキャンセル
        let long = p("long.mp4");
        let gen_long = run(
            engine,
            &[
                "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i",
                "testsrc2=s=640x480:r=30:d=10", "-c:v", "libx264",
                "-preset", "ultrafast", "-pix_fmt", "yuv420p",
                &long.to_string_lossy(),
            ],
        );
        if gen_long.is_err() {
            gen_long.map(|_| String::new())
        } else {
        let out = p("cancelled.mp4");
        let _ = std::fs::remove_file(&out);
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel2 = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(400));
            cancel2.store(true, Ordering::SeqCst);
        });
        let r = convert(
            engine,
            &long,
            &out,
            MediaKind::Video,
            &vid_settings("mp4", VideoCodecChoice::Av1),
            true,
            &cancel,
            &|_, _| {},
        );
        let part_left = std::fs::read_dir(&work)
            .map(|rd| {
                rd.flatten()
                    .any(|e| e.file_name().to_string_lossy().contains(".part."))
            })
            .unwrap_or(true);
        if !out.exists() && !part_left {
            Ok(format!("{} part残骸なし", r.result))
        } else {
            Err(format!("exists={} part_left={part_left}", out.exists()))
        }
        }
    });
    // --- フォルダ複製出力（v0.4.0） ---
    case("画像フォルダ複製 ABC123→ABC123 jxl＋対象外も完璧に再現", (|| -> Result<String, String> {
        let base = work.join("dup-img");
        let root = base.join("ABC123");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(root.join("sub")).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(root.join("empty")).map_err(|e| e.to_string())?;
        std::fs::copy(p("grad.png"), root.join("a.png")).map_err(|e| e.to_string())?;
        std::fs::copy(p("grad.png"), root.join("sub").join("b.png")).map_err(|e| e.to_string())?;
        std::fs::write(root.join("memo.txt"), b"hello duplicate").map_err(|e| e.to_string())?;
        std::fs::write(root.join("sub").join("note.md"), b"# note").map_err(|e| e.to_string())?;
        let mut s = img_settings("jxl");
        s.output_mode = OutputMode::DuplicateFolder;
        s.copy_non_targets = true;
        let dup = duplicate_output_root(&root, MediaKind::Image, &s)?;
        if dup != base.join("ABC123 jxl") {
            return Err(format!("複製先名が違う: {}", dup.display()));
        }
        let mut converted = std::collections::HashSet::new();
        for rel in ["a.png", "sub/b.png"] {
            let input = root.join(rel);
            let out = resolve_output_ex(
                &input,
                Some(Path::new(rel)),
                Some(&root),
                MediaKind::Image,
                &s,
            )?
            .ok_or("出力先が解決できない")?;
            let r = conv(engine, &input, &out, MediaKind::Image, &s, true);
            if r.error.is_some() || !out.exists() {
                return Err(format!("変換失敗 {rel}: {:?}", r.error));
            }
            converted.insert(PathBuf::from(rel));
        }
        let cancel = AtomicBool::new(false);
        let records = replicate_non_targets(
            &root,
            &dup,
            true,
            s.collision,
            &converted,
            &cancel,
        );
        let ok = dup.join("a.jxl").exists()
            && dup.join("sub").join("b.jxl").exists()
            && dup.join("empty").is_dir()
            && std::fs::read(dup.join("memo.txt")).map(|v| v == b"hello duplicate").unwrap_or(false)
            && std::fs::read(dup.join("sub").join("note.md")).map(|v| v == b"# note").unwrap_or(false)
            && !dup.join("a.png").exists()
            && records.len() == 2
            && records.iter().all(|r| r.hash_match && r.note.is_empty());
        if ok {
            Ok(format!("{} 対象外{}件ハッシュ一致・空フォルダ再現", dup.display(), records.len()))
        } else {
            Err(format!("records={records:?} dup={}", dup.display()))
        }
    })());
    case("対象外コピーOFFでは対象外ファイルが複製されない", (|| -> Result<String, String> {
        // GUIはチェックOFF時にreplicate_non_targetsを呼ばない。その条件を再現する
        let base = work.join("dup-img-off");
        let root = base.join("ABC123");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        std::fs::copy(p("grad.png"), root.join("a.png")).map_err(|e| e.to_string())?;
        std::fs::write(root.join("memo.txt"), b"hello").map_err(|e| e.to_string())?;
        let mut s = img_settings("jxl");
        s.output_mode = OutputMode::DuplicateFolder;
        s.copy_non_targets = false;
        let dup = duplicate_output_root(&root, MediaKind::Image, &s)?;
        let out = resolve_output_ex(
            &root.join("a.png"),
            Some(Path::new("a.png")),
            Some(&root),
            MediaKind::Image,
            &s,
        )?
        .ok_or("出力先が解決できない")?;
        let r = conv(engine, &root.join("a.png"), &out, MediaKind::Image, &s, true);
        if r.error.is_none() && dup.join("a.jxl").exists() && !dup.join("memo.txt").exists() {
            Ok(format!("{} 対象外なし", dup.display()))
        } else {
            Err(format!("{:?} memo_exists={}", r.error, dup.join("memo.txt").exists()))
        }
    })());
    case("複製モード＋構造再現OFFでは平坦出力・対象外コピーなし", (|| -> Result<String, String> {
        let base = work.join("dup-img-flat");
        let root = base.join("ABC123");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(root.join("sub")).map_err(|e| e.to_string())?;
        std::fs::copy(p("grad.png"), root.join("sub").join("b.png")).map_err(|e| e.to_string())?;
        std::fs::write(root.join("memo.txt"), b"hello").map_err(|e| e.to_string())?;
        let mut s = img_settings("jxl");
        s.output_mode = OutputMode::DuplicateFolder;
        s.set_copy_non_targets(true); // 構造も自動ON
        s.set_preserve_structure(false); // 対象外も自動OFF
        if s.preserve_structure || s.copy_non_targets {
            return Err("チェック遷移が不正".into());
        }
        let dup = duplicate_output_root(&root, MediaKind::Image, &s)?;
        let input = root.join("sub").join("b.png");
        let out = resolve_output_ex(&input, Some(Path::new("sub/b.png")), Some(&root), MediaKind::Image, &s)?
            .ok_or("出力先が解決できない")?;
        if out != dup.join("b.jxl") {
            return Err(format!("平坦出力になっていない: {}", out.display()));
        }
        let r = conv(engine, &input, &out, MediaKind::Image, &s, true);
        // GUI条件（構造ON＋対象外ON）でないため対象外コピーは呼ばれない
        if r.error.is_none() && dup.join("b.jxl").exists() && !dup.join("sub").exists() && !dup.join("memo.txt").exists() {
            Ok(format!("{} 直下へ平坦出力", dup.display()))
        } else {
            Err(format!("{:?} sub={} memo={}", r.error, dup.join("sub").exists(), dup.join("memo.txt").exists()))
        }
    })());
    case("動画フォルダ複製 ABC123→ABC123 mp4 H.265", (|| -> Result<String, String> {
        let base = work.join("dup-vid");
        let root = base.join("ABC123");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        std::fs::copy(p("h264.mp4"), root.join("movie.mp4")).map_err(|e| e.to_string())?;
        let mut s = vid_settings("mp4", VideoCodecChoice::H265);
        s.output_mode = OutputMode::DuplicateFolder;
        let dup = duplicate_output_root(&root, MediaKind::Video, &s)?;
        if dup != base.join("ABC123 mp4 H.265") {
            return Err(format!("複製先名が違う: {}", dup.display()));
        }
        let out = resolve_output_ex(
            &root.join("movie.mp4"),
            Some(Path::new("movie.mp4")),
            Some(&root),
            MediaKind::Video,
            &s,
        )?
        .ok_or("出力先が解決できない")?;
        let r = conv(engine, &root.join("movie.mp4"), &out, MediaKind::Video, &s, true);
        if r.error.is_none() && dup.join("movie.mp4").exists() {
            Ok(format!("{} サイズ {}", dup.display(), r.size_comparison))
        } else {
            Err(format!("{:?} out={}", r.error, out.display()))
        }
    })());
    case("元ファイルのハッシュ不変", {
        let mut changed = Vec::new();
        for (path, h) in &src_hashes {
            match sha256_file(path) {
                Ok(h2) if &h2 == h => {}
                _ => changed.push(path.to_string_lossy().to_string()),
            }
        }
        if changed.is_empty() {
            Ok(format!("{}ファイル不変", src_hashes.len()))
        } else {
            Err(format!("変化: {changed:?}"))
        }
    });
    // h265_out/av1_out は後続ケースで使うため束縛を維持
    let _ = (&mut h265_out, &mut av1_out);

    let all_ok = results.iter().all(|r| r.ok);
    (results, all_ok)
}
