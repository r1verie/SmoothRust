//! The Settings header shares its hit targets with the window drag area.

use super::*;

pub(super) fn header(dpi: i32) -> RECT {
    let p = |v: i32| v * dpi / 96;
    RECT { left: p(16), top: p(16), right: p(SIDE - 16), bottom: p(72) }
}

pub(crate) fn header_at(dpi: i32, x: i32, y: i32) -> Option<Nav> {
    let r = header(dpi);
    (x >= r.left && x < r.right && y >= r.top && y < r.bottom).then_some(Nav::Logo)
}

pub(super) fn labels(ink: &mut Ink, lg: RECT, dpi: i32, t: &Theme) {
    let p = |v: i32| v * dpi / 96;
    ink.icon(17.0, "\u{E713}", RECT { left: lg.left + p(10), top: lg.top + p(12), right: lg.left + p(42), bottom: lg.top + p(44) }, t.on_accent, DT_CENTER);
    let tx = lg.left + p(48);
    ink.bold(14.0, t!("Параметры", "Settings", ar: "الإعدادات", ja: "設定", pt: "Configurações", zh: "设置", es: "Configuración", de: "Einstellungen", fr: "Paramètres", tr: "Ayarlar", tw: "設定", ko: "설정", uk: "Параметри", pl: "Ustawienia"), RECT { left: tx, top: lg.top + p(9), right: lg.right - p(8), bottom: lg.top + p(29) }, t.fg, DT_LEFT);
    ink.body(12.0, t!("Обзор системы", "System overview", ar: "نظرة عامة على النظام", ja: "システムの概要", pt: "Visão geral do sistema", zh: "系统概览", cs: "Přehled systému", es: "Resumen del sistema", de: "Systemübersicht", fr: "Vue d’ensemble", tr: "Sisteme genel bakış", tw: "系統概觀", ko: "시스템 개요", uk: "Огляд системи", pl: "Przegląd systemu"), RECT { left: tx, top: lg.top + p(28), right: lg.right - p(8), bottom: lg.top + p(47) }, t.dim, DT_LEFT);
}
