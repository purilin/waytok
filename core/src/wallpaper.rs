use anyhow::{Context, Result, anyhow};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{ImageError, RgbImage, imageops};
use serde::Serialize;
use std::{
    env, fs,
    io::Cursor,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::SystemTime,
};

const FALLBACK_MONOCHROME_SEED: &str = "#146754";
const HUE_BUCKETS: usize = 24;
const MAX_PALETTE_COLORS: usize = 5;
const MIN_HUE_GAP_DEG: f32 = 22.0;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WallpaperTheme {
    pub path: String,
    pub source: String,
    pub seed: String,
    pub palette: Vec<String>,
    pub thumbnail: String,
}

fn home_dir() -> Option<PathBuf> {
    env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn xdg_dir(var: &str, fallback_rel: &str) -> Option<PathBuf> {
    env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| home_dir().map(|h| h.join(fallback_rel)))
}

fn is_readable_file(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file()) && fs::File::open(path).is_ok()
}

fn strip_matching_quotes(s: &str) -> &str {
    let s = s.trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

fn unescape_toml_string(s: &str) -> String {
    let trimmed = s.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('\'') && trimmed.ends_with('\'') {
        return trimmed[1..trimmed.len() - 1].to_string();
    }
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        let inner = &trimmed[1..trimmed.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('\\') => out.push('\\'),
                    Some('"') => out.push('"'),
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        return out;
    }
    trimmed.to_string()
}

fn strip_comment(line: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '#' if !in_single && !in_double => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn decode_percent(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| input.to_string())
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn normalize_path(raw: &str, home: Option<&Path>) -> Option<PathBuf> {
    let unquoted = strip_matching_quotes(raw).trim();
    if unquoted.is_empty() {
        return None;
    }
    let cleaned = if let Some(rest) = unquoted.strip_prefix("file://") {
        decode_percent(rest)
    } else {
        unquoted.to_string()
    };
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        return home.map(|h| h.join(rest));
    }
    if trimmed == "~" {
        return home.map(Path::to_path_buf);
    }
    Some(PathBuf::from(trimmed))
}

fn parse_noctalia_toml(content: &str, home: Option<&Path>) -> Vec<PathBuf> {
    let mut monitors = Vec::new();
    let mut last = Vec::new();
    let mut defaults = Vec::new();
    let mut section = String::new();

    for raw_line in content.lines() {
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_string();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != "path" {
            continue;
        }
        let unescaped = unescape_toml_string(value);
        let Some(path) = normalize_path(&unescaped, home) else {
            continue;
        };
        if section.starts_with("wallpaper.monitors.") {
            monitors.push(path);
        } else if section == "wallpaper.last" {
            last.push(path);
        } else if section == "wallpaper.default" {
            defaults.push(path);
        }
    }

    monitors.extend(last);
    monitors.extend(defaults);
    monitors
}

fn detect_noctalia() -> Option<(PathBuf, String)> {
    let settings = xdg_dir("XDG_STATE_HOME", ".local/state")?.join("noctalia/settings.toml");
    let content = fs::read_to_string(settings).ok()?;
    let home = home_dir();
    parse_noctalia_toml(&content, home.as_deref())
        .into_iter()
        .find(|p| is_readable_file(p))
        .map(|p| (p, "Noctalia".into()))
}

fn parse_swww_cache_bytes(bytes: &[u8], home: Option<&Path>) -> Vec<PathBuf> {
    bytes
        .split(|&b| b == 0 || b == b'\n' || b == b'\r')
        .filter_map(|chunk| std::str::from_utf8(chunk).ok())
        .filter_map(|segment| normalize_path(segment, home))
        .collect()
}

fn detect_swww_awww() -> Option<(PathBuf, String)> {
    let cache_root = xdg_dir("XDG_CACHE_HOME", ".cache")?;
    let home = home_dir();
    let mut files: Vec<(SystemTime, PathBuf, &'static str)> = Vec::new();

    for (dir_name, label) in [("swww", "swww"), ("awww", "awww")] {
        let dir = cache_root.join(dir_name);
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                continue;
            }
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            files.push((modified, entry.path(), label));
        }
    }

    files.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (_, cache_file, label) in files {
        let Ok(bytes) = fs::read(&cache_file) else {
            continue;
        };
        if let Some(found) = parse_swww_cache_bytes(&bytes, home.as_deref())
            .into_iter()
            .find(|p| is_readable_file(p))
        {
            return Some((found, label.into()));
        }
    }
    None
}

fn parse_waypaper_ini(content: &str, home: Option<&Path>) -> Option<PathBuf> {
    let mut in_settings = false;
    let mut fallback = None;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let sec = line[1..line.len() - 1].trim();
            in_settings = sec.eq_ignore_ascii_case("Settings");
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if !key.trim().eq_ignore_ascii_case("wallpaper") {
            continue;
        }
        if let Some(path) = normalize_path(value, home) {
            if in_settings {
                return Some(path);
            }
            if fallback.is_none() {
                fallback = Some(path);
            }
        }
    }
    fallback
}

fn detect_waypaper() -> Option<(PathBuf, String)> {
    let config = xdg_dir("XDG_CONFIG_HOME", ".config")?.join("waypaper/config.ini");
    let content = fs::read_to_string(config).ok()?;
    let home = home_dir();
    let path = parse_waypaper_ini(&content, home.as_deref())?;
    is_readable_file(&path).then(|| (path, "Waypaper".into()))
}

fn parse_swaybg_or_wbg_cmdline(cmdline: &[u8], home: Option<&Path>) -> Option<(PathBuf, String)> {
    let args: Vec<&str> = cmdline
        .split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .filter_map(|s| std::str::from_utf8(s).ok())
        .collect();
    let exe = Path::new(args.first()?)
        .file_name()
        .and_then(|n| n.to_str())?;

    if exe == "swaybg" {
        let mut iter = args.iter().skip(1);
        while let Some(&arg) = iter.next() {
            if arg == "-i" || arg == "--image" {
                if let Some(&val) = iter.next()
                    && let Some(path) = normalize_path(val, home)
                {
                    return Some((path, "swaybg".into()));
                }
            } else if let Some(val) = arg.strip_prefix("--image=")
                && let Some(path) = normalize_path(val, home)
            {
                return Some((path, "swaybg".into()));
            }
        }
    } else if exe == "wbg" {
        for &arg in args.iter().skip(1) {
            if arg.starts_with('-') {
                continue;
            }
            if let Some(path) = normalize_path(arg, home) {
                return Some((path, "wbg".into()));
            }
        }
    }
    None
}

fn detect_proc_wallpaper() -> Option<(PathBuf, String)> {
    let my_uid = unsafe { libc::geteuid() };
    let home = home_dir();
    let entries = fs::read_dir("/proc").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if !name_str.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.uid() != my_uid {
            continue;
        }
        let Ok(cmdline) = fs::read(entry.path().join("cmdline")) else {
            continue;
        };
        if let Some((path, label)) = parse_swaybg_or_wbg_cmdline(&cmdline, home.as_deref())
            && is_readable_file(&path)
        {
            return Some((path, label));
        }
    }
    None
}

fn parse_hyprpaper_conf(content: &str, home: Option<&Path>) -> Vec<PathBuf> {
    let mut wallpapers = Vec::new();
    let mut preloads = Vec::new();
    for raw_line in content.lines() {
        let line = strip_comment(raw_line).trim();
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let val = value.trim();
        if key == "wallpaper" {
            let target = val.split_once(',').map_or(val, |(_, rhs)| rhs).trim();
            let target = target
                .strip_prefix("contain:")
                .or_else(|| target.strip_prefix("tile:"))
                .unwrap_or(target)
                .trim();
            if let Some(path) = normalize_path(target, home) {
                wallpapers.push(path);
            }
        } else if key == "preload"
            && let Some(path) = normalize_path(val, home)
        {
            preloads.push(path);
        }
    }
    wallpapers.extend(preloads);
    wallpapers
}

fn detect_hyprpaper() -> Option<(PathBuf, String)> {
    let config = xdg_dir("XDG_CONFIG_HOME", ".config")?.join("hypr/hyprpaper.conf");
    let content = fs::read_to_string(config).ok()?;
    let home = home_dir();
    parse_hyprpaper_conf(&content, home.as_deref())
        .into_iter()
        .find(|p| is_readable_file(p))
        .map(|p| (p, "Hyprpaper".into()))
}

fn parse_kde_plasma_appletsrc(content: &str, home: Option<&Path>) -> Vec<PathBuf> {
    content
        .lines()
        .filter_map(|line| line.trim().strip_prefix("Image="))
        .filter_map(|val| normalize_path(val, home))
        .collect()
}

fn detect_kde_plasma() -> Option<(PathBuf, String)> {
    let config =
        xdg_dir("XDG_CONFIG_HOME", ".config")?.join("plasma-org.kde.plasma.desktop-appletsrc");
    let content = fs::read_to_string(config).ok()?;
    let home = home_dir();
    parse_kde_plasma_appletsrc(&content, home.as_deref())
        .into_iter()
        .find(|p| is_readable_file(p))
        .map(|p| (p, "KDE Plasma".into()))
}

fn gsettings_get(schema: &str, key: &str) -> Option<String> {
    let output = Command::new("gsettings")
        .args(["get", schema, key])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

fn detect_gnome() -> Option<(PathBuf, String)> {
    let desktop = env::var("XDG_CURRENT_DESKTOP").ok()?;
    if !desktop.to_ascii_lowercase().contains("gnome") {
        return None;
    }
    let home = home_dir();
    let prefer_dark = gsettings_get("org.gnome.desktop.interface", "color-scheme")
        .is_some_and(|s| s.contains("prefer-dark"));
    let keys = if prefer_dark {
        ["picture-uri-dark", "picture-uri"]
    } else {
        ["picture-uri", "picture-uri-dark"]
    };
    for key in keys {
        if let Some(raw) = gsettings_get("org.gnome.desktop.background", key)
            && let Some(path) = normalize_path(&raw, home.as_deref())
            && is_readable_file(&path)
        {
            return Some((path, "GNOME".into()));
        }
    }
    None
}

pub fn detect_wallpaper() -> Option<(PathBuf, String)> {
    detect_noctalia()
        .or_else(detect_swww_awww)
        .or_else(detect_waypaper)
        .or_else(detect_proc_wallpaper)
        .or_else(detect_hyprpaper)
        .or_else(detect_kde_plasma)
        .or_else(detect_gnome)
}

fn rgb_to_hsv_and_l(r: u8, g: u8, b: u8) -> (f32, f32, f32, f32) {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let delta = max - min;

    let h = if delta < 1e-6 {
        0.0
    } else if (max - rf).abs() < 1e-6 {
        60.0 * (((gf - bf) / delta).rem_euclid(6.0))
    } else if (max - gf).abs() < 1e-6 {
        60.0 * (((bf - rf) / delta) + 2.0)
    } else {
        60.0 * (((rf - gf) / delta) + 4.0)
    };
    let s = if max > 1e-6 { delta / max } else { 0.0 };
    let v = max;
    let l = 0.5 * (max + min);
    (h, s, v, l)
}

fn hue_distance(a: f32, b: f32) -> f32 {
    let d = (a - b).abs();
    d.min(360.0 - d)
}

fn format_hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

#[derive(Clone, Copy)]
struct ColorCandidate {
    weight: f32,
    rgb: [u8; 3],
    h: f32,
    s: f32,
    l: f32,
}

fn seed_score(c: &ColorCandidate, max_weight: f32) -> f32 {
    let prominence = (c.weight / max_weight.max(1e-6)).powf(0.45);
    let l_score = (1.0 - ((c.l - 0.48).abs() / 0.44).powi(2)).clamp(0.05, 1.0);
    let s_score = (1.0 - ((c.s - 0.62).abs() / 0.54).powi(2)).clamp(0.10, 1.0);
    prominence.max(0.20) * (0.20 + 0.80 * l_score) * (0.20 + 0.80 * s_score)
}

fn extract_palette_and_seed(rgb: &RgbImage) -> (String, Vec<String>) {
    let small = imageops::resize(rgb, 64, 64, imageops::FilterType::Triangle);
    let mut buckets = [(0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64); HUE_BUCKETS];
    let mut avg_r = 0.0_f64;
    let mut avg_g = 0.0_f64;
    let mut avg_b = 0.0_f64;
    let mut total_pixels = 0.0_f64;

    for px in small.pixels() {
        let [r, g, b] = px.0;
        avg_r += r as f64;
        avg_g += g as f64;
        avg_b += b as f64;
        total_pixels += 1.0;

        let (h, s, v, l) = rgb_to_hsv_and_l(r, g, b);
        let chroma = v * s;
        if v < 0.12 || l < 0.08 || l > 0.94 || s < 0.12 || chroma < 0.07 {
            continue;
        }
        let bin = ((h / (360.0 / HUE_BUCKETS as f32)).floor() as usize) % HUE_BUCKETS;
        let l_weight = 1.0 - ((l - 0.50).abs() * 1.35).min(0.82);
        let weight = ((0.25 + chroma * 1.6) * l_weight) as f64;
        let bucket = &mut buckets[bin];
        bucket.0 += weight;
        bucket.1 += r as f64 * weight;
        bucket.2 += g as f64 * weight;
        bucket.3 += b as f64 * weight;
    }

    let mut candidates: Vec<ColorCandidate> = buckets
        .iter()
        .filter(|b| b.0 > 0.0)
        .map(|b| {
            let rgb = [
                (b.1 / b.0).round().clamp(0.0, 255.0) as u8,
                (b.2 / b.0).round().clamp(0.0, 255.0) as u8,
                (b.3 / b.0).round().clamp(0.0, 255.0) as u8,
            ];
            let (h, s, _v, l) = rgb_to_hsv_and_l(rgb[0], rgb[1], rgb[2]);
            ColorCandidate {
                weight: b.0 as f32,
                rgb,
                h,
                s,
                l,
            }
        })
        .collect();

    if candidates.is_empty() {
        let fallback_rgb = if total_pixels > 0.0 {
            [
                (avg_r / total_pixels).round().clamp(0.0, 255.0) as u8,
                (avg_g / total_pixels).round().clamp(0.0, 255.0) as u8,
                (avg_b / total_pixels).round().clamp(0.0, 255.0) as u8,
            ]
        } else {
            [0, 0, 0]
        };
        let (_, avg_s, avg_v, avg_l) =
            rgb_to_hsv_and_l(fallback_rgb[0], fallback_rgb[1], fallback_rgb[2]);
        let seed = if avg_s >= 0.08 && avg_v >= 0.08 && avg_l <= 0.94 {
            format_hex(fallback_rgb)
        } else {
            FALLBACK_MONOCHROME_SEED.to_string()
        };
        return (seed.clone(), vec![seed]);
    }

    candidates.sort_by(|a, b| b.weight.total_cmp(&a.weight));

    let mut chosen: Vec<ColorCandidate> = Vec::with_capacity(MAX_PALETTE_COLORS);
    for candidate in &candidates {
        if chosen
            .iter()
            .all(|picked| hue_distance(candidate.h, picked.h) >= MIN_HUE_GAP_DEG)
        {
            chosen.push(*candidate);
            if chosen.len() == MAX_PALETTE_COLORS {
                break;
            }
        }
    }

    let max_weight = chosen[0].weight;
    let best_seed = chosen
        .iter()
        .max_by(|a, b| seed_score(a, max_weight).total_cmp(&seed_score(b, max_weight)))
        .map(|c| format_hex(c.rgb))
        .unwrap_or_else(|| FALLBACK_MONOCHROME_SEED.to_string());

    let palette = chosen.into_iter().map(|c| format_hex(c.rgb)).collect();
    (best_seed, palette)
}

pub fn extract_wallpaper_theme(custom_path: Option<&str>) -> Result<WallpaperTheme> {
    let (path, source) = match custom_path.map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) => {
            let home = home_dir();
            let resolved = normalize_path(p, home.as_deref()).unwrap_or_else(|| PathBuf::from(p));
            (resolved, "自定义壁纸".to_string())
        }
        None => detect_wallpaper().context("未检测到当前桌面壁纸，可手动选择壁纸图片")?,
    };

    let img = image::open(&path).map_err(|err| match err {
        ImageError::Unsupported(_) => anyhow!("暂不支持该壁纸格式，请选择 PNG 或 JPG 图片"),
        ImageError::Decoding(_) => anyhow!("壁纸图片解码失败，请选择 PNG 或 JPG 图片"),
        other => anyhow!("读取壁纸图片失败：{other}"),
    })?;

    let rgb = img.to_rgb8();
    let (seed, palette) = extract_palette_and_seed(&rgb);

    let thumb = img.thumbnail(160, 96);
    let mut png_bytes = Cursor::new(Vec::new());
    thumb
        .write_to(&mut png_bytes, image::ImageFormat::Png)
        .context("生成壁纸缩略图失败")?;
    let thumbnail = format!(
        "data:image/png;base64,{}",
        STANDARD.encode(png_bytes.into_inner())
    );

    Ok(WallpaperTheme {
        path: path.to_string_lossy().into_owned(),
        source,
        seed,
        palette,
        thumbnail,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::rgb;
    use image::Rgb;

    #[test]
    fn parses_noctalia_toml_sections_in_priority_order() {
        let toml = r#"
# Noctalia shell state
[wallpaper.default]
path = "~/Pictures/default.jpg"

[wallpaper.last]
path = '/var/walls/last.png'

[wallpaper.monitors.DP-3]
path = "~/Pictures/active-dp3.png" # active monitor

[wallpaper.monitors."HDMI-A-1"]
path = "/srv/walls/hdmi.png"

[other]
path = "/should/be/ignored.png"
"#;
        let home = Path::new("/home/tester");
        let parsed = parse_noctalia_toml(toml, Some(home));
        assert_eq!(
            parsed,
            vec![
                PathBuf::from("/home/tester/Pictures/active-dp3.png"),
                PathBuf::from("/srv/walls/hdmi.png"),
                PathBuf::from("/var/walls/last.png"),
                PathBuf::from("/home/tester/Pictures/default.jpg"),
            ]
        );
    }

    #[test]
    fn parses_waypaper_ini_and_swww_cache() {
        let ini = r#"
[Settings]
language = en
folder = ~/Pictures/Wallpapers
wallpaper = ~/Pictures/Wallpapers/alpine.png
backend = swww
"#;
        let home = Path::new("/home/alice");
        assert_eq!(
            parse_waypaper_ini(ini, Some(home)),
            Some(PathBuf::from("/home/alice/Pictures/Wallpapers/alpine.png"))
        );

        let swww_bytes = b"Lanczos3\0/home/alice/walls/night.png\0";
        let swww_paths = parse_swww_cache_bytes(swww_bytes, Some(home));
        assert!(swww_paths.contains(&PathBuf::from("/home/alice/walls/night.png")));
    }

    #[test]
    fn parses_swaybg_wbg_hyprpaper_and_kde() {
        let home = Path::new("/home/bob");
        assert_eq!(
            parse_swaybg_or_wbg_cmdline(
                b"/usr/bin/swaybg\0-o\0DP-1\0-i\0~/bg.png\0-m\0fill\0",
                Some(home)
            ),
            Some((PathBuf::from("/home/bob/bg.png"), "swaybg".into()))
        );
        assert_eq!(
            parse_swaybg_or_wbg_cmdline(b"wbg\0-s\0/tmp/wbg.jpg\0", Some(home)),
            Some((PathBuf::from("/tmp/wbg.jpg"), "wbg".into()))
        );

        let hypr = "preload = ~/p.png\nwallpaper = DP-1, contain:~/w.jpg\n";
        assert_eq!(
            parse_hyprpaper_conf(hypr, Some(home)),
            vec![
                PathBuf::from("/home/bob/w.jpg"),
                PathBuf::from("/home/bob/p.png"),
            ]
        );

        let kde = "[Containments][1][Wallpaper][org.kde.image][General]\nImage=file:///home/bob/My%20Wall.png\n";
        assert_eq!(
            parse_kde_plasma_appletsrc(kde, Some(home)),
            vec![PathBuf::from("/home/bob/My Wall.png")]
        );
    }

    #[test]
    fn extracts_palette_seed_and_thumbnail_from_synthetic_image() {
        let mut img = RgbImage::from_pixel(320, 180, Rgb([28, 128, 198]));
        for y in 0..90 {
            for x in 0..140 {
                img.put_pixel(x, y, Rgb([218, 92, 62]));
            }
        }
        for y in 90..180 {
            for x in 200..320 {
                img.put_pixel(x, y, Rgb([52, 168, 112]));
            }
        }
        let path = env::temp_dir().join(format!("waytok-wall-test-{}.png", std::process::id()));
        img.save(&path).unwrap();

        let theme = extract_wallpaper_theme(Some(path.to_str().unwrap())).unwrap();
        fs::remove_file(&path).unwrap();

        assert_eq!(theme.source, "自定义壁纸");
        assert!(rgb(&theme.seed).is_ok(), "invalid seed: {}", theme.seed);
        assert!(
            theme.palette.len() >= 3 && theme.palette.len() <= MAX_PALETTE_COLORS,
            "palette={:?}",
            theme.palette
        );
        assert!(theme.palette.contains(&theme.seed));
        for hex in &theme.palette {
            assert!(rgb(hex).is_ok(), "invalid palette hex: {hex}");
        }
        assert!(theme.thumbnail.starts_with("data:image/png;base64,"));
        let decoded = STANDARD
            .decode(theme.thumbnail.trim_start_matches("data:image/png;base64,"))
            .unwrap();
        let thumb_img = image::load_from_memory(&decoded).unwrap();
        assert!(thumb_img.width() <= 160 && thumb_img.height() <= 96);
    }

    #[test]
    fn monochrome_wallpaper_falls_back_to_default_seed() {
        let mono = RgbImage::from_pixel(64, 64, Rgb([128, 128, 128]));
        let (seed, palette) = extract_palette_and_seed(&mono);
        assert_eq!(seed, FALLBACK_MONOCHROME_SEED);
        assert_eq!(palette, vec![FALLBACK_MONOCHROME_SEED.to_string()]);
    }

    #[test]
    fn unsupported_wallpaper_format_returns_clear_error() {
        let path = env::temp_dir().join(format!("waytok-wall-test-{}.webp", std::process::id()));
        // Minimal RIFF/WEBP header bytes
        fs::write(&path, b"RIFF\x10\x00\x00\x00WEBPVP8 \x00\x00\x00\x00").unwrap();
        let err = extract_wallpaper_theme(Some(path.to_str().unwrap()))
            .unwrap_err()
            .to_string();
        fs::remove_file(&path).unwrap();
        assert!(err.contains("暂不支持该壁纸格式"), "{err}");
    }
}
