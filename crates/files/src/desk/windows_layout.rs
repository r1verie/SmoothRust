//! Read a saved Explorer grid (including Windows 11 multi-monitor IconLayouts) when Permanent started without a live snapshot.
use super::*;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RegGetValueW};

struct MonitorLayout {
    cols: i32,
    rows: i32,
    primary: bool,
    items: Vec<(String, i32, i32)>,
}

const TAG: [u8; 12] = [2, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0];

fn decode_names(data: &[u8]) -> Option<(Vec<Option<String>>, usize)> {
    let u16_at = |at: usize| Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?));
    let u32_at = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
    if u16_at(16)? != 3 { return None; }
    let count = u32_at(24)? as usize;
    if !(1..=4096).contains(&count) { return None; }
    let mut at = 28;
    let mut names = Vec::with_capacity(count);
    for _ in 0..count {
        let length = u32_at(at + 4)? as usize;
        if !(4..=1024).contains(&length) { return None; }
        let bytes = data.get(at + 12..at + 4 + length * 2)?;
        let units: Vec<_> = bytes.chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]])).collect();
        let name = String::from_utf16(&units).ok()?;
        if name.is_empty() || name.contains(['\0', '\t', '\n', '\r']) { return None; }
        names.push(Some(name));
        at += 8 + length * 2;
    }
    Some((names, at))
}

fn decode_multimon(data: &[u8], names: &[Option<String>], start: usize) -> Option<Vec<MonitorLayout>> {
    let u16_at = |at: usize| Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?));
    let u32_at = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
    let mut best: Option<Vec<MonitorLayout>> = None;
    let mut i = start;
    while i + 20 <= data.len() {
        if data[i..i + 12] != TAG {
            i += 1;
            continue;
        }
        let mon_count = u32_at(i + 12)? as usize;
        let pad = u32_at(i + 16)?;
        if !(1..=8).contains(&mon_count) || pad != 0 {
            i += 1;
            continue;
        }
        let mut cur = i + 20;
        let mut monitors = Vec::with_capacity(mon_count);
        let mut total_items = 0usize;
        let mut ok = true;
        for _ in 0..mon_count {
            if cur + 32 > data.len() || data[cur..cur + 12] != TAG {
                ok = false;
                break;
            }
            let cols = u32_at(cur + 12)? as i32;
            let rows = u32_at(cur + 16)? as i32;
            let primary = u32_at(cur + 20)? != 0;
            let n_items = u32_at(cur + 24)? as usize;
            let z = u32_at(cur + 28)?;
            if !(1..=256).contains(&cols) || !(1..=256).contains(&rows) || n_items > names.len() || z != 0 {
                ok = false;
                break;
            }
            cur += 32;
            if cur + n_items * 10 > data.len() {
                ok = false;
                break;
            }
            let mut items = Vec::with_capacity(n_items);
            for _ in 0..n_items {
                let fx = f32::from_bits(u32_at(cur)?);
                let fy = f32::from_bits(u32_at(cur + 4)?);
                let idx = u16_at(cur + 8)? as usize;
                if !fx.is_finite() || !fy.is_finite() || fx.fract() != 0.0 || fy.fract() != 0.0 || fx.abs() >= 256.0 || fy.abs() >= 256.0 {
                    ok = false;
                    break;
                }
                let Some(Some(name)) = names.get(idx) else {
                    ok = false;
                    break;
                };
                items.push((name.clone(), fx as i32, fy as i32));
                cur += 10;
            }
            if !ok { break; }
            total_items += n_items;
            monitors.push(MonitorLayout { cols, rows, primary, items });
        }
        if ok && total_items > 0 {
            best = Some(monitors);
            i = cur;
        } else {
            i += 1;
        }
    }
    best
}

fn decode_legacy(data: &[u8], names: &mut [Option<String>], at: usize) -> Option<Vec<MonitorLayout>> {
    let u16_at = |at: usize| Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?));
    let u32_at = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
    let mut at = at + 64;
    let mut items = Vec::with_capacity(names.len());
    for _ in 0..names.len() {
        let coordinate = |n| {
            let value = f32::from_bits(u32_at(n)?);
            (value.is_finite() && value.fract() == 0.0 && value.abs() < 256.0).then_some(value as i32)
        };
        let (x, y) = (coordinate(at)?, coordinate(at + 4)?);
        let name = names.get_mut(u16_at(at + 8)? as usize)?.take()?;
        items.push((name, x, y));
        at += 10;
    }
    Some(vec![MonitorLayout { cols: 25, rows: 15, primary: true, items }])
}

fn decode(data: &[u8]) -> Option<Vec<MonitorLayout>> {
    let (mut names, at) = decode_names(data)?;
    decode_multimon(data, &names, at).or_else(|| decode_legacy(data, &mut names, at))
}

fn registry() -> Option<Vec<u8>> {
    let key = w(r"Software\Microsoft\Windows\Shell\Bags\1\Desktop");
    let value = w("IconLayouts");
    let mut size = 0;
    unsafe {
        if RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), RRF_RT_REG_BINARY, ptr::null_mut(), ptr::null_mut(), &mut size) != 0
            || !(28..=1_048_576).contains(&size)
        {
            return None;
        }
        let mut bytes = vec![0; size as usize];
        if RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), RRF_RT_REG_BINARY, ptr::null_mut(), bytes.as_mut_ptr().cast(), &mut size) != 0 {
            return None;
        }
        bytes.truncate(size as usize);
        Some(bytes)
    }
}

pub(crate) fn primary_grid() -> Option<(i32, i32)> {
    let layouts = registry().and_then(|b| decode(&b))?;
    let prim = layouts.iter().find(|m| m.primary).or_else(|| layouts.first())?;
    Some((prim.cols, prim.rows))
}

fn match_name<'a>(names: &'a [String], win_name: &str) -> Option<&'a String> {
    if win_name.eq_ignore_ascii_case("::{645FF040-5081-101B-9F08-00AA002F954E}") {
        return names.iter().find(|n| **n == BIN || n.eq_ignore_ascii_case(win_name));
    }
    names.iter().find(|item| item.eq_ignore_ascii_case(win_name)).or_else(|| {
        names.iter().find(|item| Path::new(item).file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(win_name)))
    })
}

pub(super) fn import(names: &[String], grid: &Grid) {
    let file = pos_file();
    let target = file.with_file_name("windows-layout-v5.txt");
    if target.metadata().is_ok_and(|m| m.len() > 0) { return; }
    let Some(monitors) = registry().and_then(|b| decode(&b)) else { return; };
    // A monitor can be absent while the shell starts. Do not cache a partial import.
    if grid.areas.len() < monitors.len() { return; }
    let mut text = String::new();
    let mut sec_idx = 1usize;
    for mon in &monitors {
        let area = if mon.primary {
            grid.areas.first().copied()
        } else {
            let a = grid.areas.get(sec_idx).copied();
            sec_idx += 1;
            a
        };
        let Some((al, at, ar, ab)) = area else { continue };
        let first_c = (al + grid.cx - 1).div_euclid(grid.cx);
        let first_r = (at + grid.cy - 1).div_euclid(grid.cy);
        let max_c = first_c + ((ar - al + grid.cx / 6) / grid.cx - 1).max(0);
        let max_r = first_r + ((ab - at + grid.cy / 6) / grid.cy - 1).max(0);
        for (win_name, col, row) in &mon.items {
            let Some(actual) = match_name(names, win_name) else { continue };
            let c = (first_c + *col).clamp(first_c, max_c);
            let r = (first_r + *row).clamp(first_r, max_r);
            let (x, y) = grid.at((c, r));
            if place::loose_cell(grid, (x, y)).is_some() {
                text.push_str(&format!("{x}\t{y}\t{actual}\n"));
            }
        }
    }
    if text.is_empty() { return; }
    if let Some(parent) = target.parent() { let _ = fs::create_dir_all(parent); }
    let backup = file.with_file_name("desktop-icons.before-windows-import.txt");
    if file.exists() && !backup.exists() && fs::copy(&file, backup).is_err() { return; }
    let _ = fs::write(target, text);
}
