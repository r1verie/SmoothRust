//! Drawing of the command rows.

use super::cache::program_icon;
use super::*;

/// The button at the right end of a row: a folder (shows the file in Explorer) or a trash can.
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn side_button(ink: &mut Ink, mem: HDC, r: RECT, right: i32, t: &Theme, dpi: i32, glyph: &str, color: u32) {
    let p = |v: i32| (v as f64 * (dpi as f64 / 96.0)) as i32;
    let (btn, bh) = (p(SIDE_BTN), p(26));
    let top = (r.top + r.bottom - bh) / 2;
    let br = RECT { left: right - btn, top, right, bottom: top + bh };
    unsafe { glass::with_canvas(mem, |g| glass::field(g, br, t, if t.square { 0 } else { p(8) }, 0.0)); }
    ink.icon(13.0, glyph, br, color, DT_CENTER);
}

/// A `Row::Item`: label (with an optional hint) on the left, the dim or accent value on the right, and either the
/// arrow of a clickable row, a check for a default, or the button of a reveal row (folder) or of a paired device (trash can).
pub(crate) unsafe fn paint_item(mem: HDC, ink: &mut Ink, a: &App, t: &Theme, r: RECT, inner: RECT, hint: Option<&str>, label: &str, value: &str, cmd: &Cmd, p: &dyn Fn(i32) -> i32) {
    let mut inner = inner;
    if let Cmd::Uninstall(_, src) = cmd {
        // the program's icon on the left, as in Windows' list
        let sz = p(24);
        let ic = unsafe { program_icon(src, sz) };
        unsafe { DrawIconEx(mem, inner.left, (inner.top + inner.bottom - sz) / 2, ic, sz, sz, 0, null_mut(), DI_NORMAL); }
        inner.left += sz + p(12);
    }
    let bt = if let Cmd::BtDevice(id) = cmd { Some(id.as_str()) } else { None };
    let armed = a.armed.as_deref() == Some(bt.unwrap_or(label)); // two devices can have one name
    let value = if armed { t!("Нажмите ещё раз", "Click again", ar: "انقر مرة أخرى", ja: "もう一度クリック", pt: "Clique de novo", zh: "再次点击", es: "Haz clic de nuevo", de: "Erneut klicken", fr: "Cliquez à nouveau", tr: "Tekrar tıkla", tw: "再按一下", uk: "Натисніть ще раз", pl: "Kliknij ponownie").to_string() } else { value.to_string() };
    let reveal = bt.is_some();
    let btn = p(SIDE_BTN);
    let avail = (inner.right - inner.left - if reveal { btn + p(26) } else { p(38) }).max(0);
    let vw = unsafe { text_width(mem, a.fonts[0], &value) }.min(avail / 2);
    let lw = unsafe { text_width(mem, a.fonts[0], label) }.min((avail - vw).max(avail / 2));
    let lr = RECT { right: if hint.is_some() { (inner.right - if reveal { btn + p(16) } else { p(28) } - vw).max(inner.left + lw) } else { inner.left + lw }, ..inner };
    row_label(ink, label, hint, r, lr, if armed { t.bad } else { t.fg }, t.dim, p);
    let color = if armed { t.bad } else if matches!(cmd, Cmd::Portal) || matches!(cmd, Cmd::Vpn(v) if v.on) || value == t!("Подключено", "Connected", ar: "متصل", ja: "接続済み", pt: "Conectado", zh: "已连接", cs: "Připojeno", es: "Conectado", de: "Verbunden", fr: "Connecté", tr: "Bağlı", tw: "已連線", ko: "연결됨", uk: "Підключено", pl: "Połączono") { t.accent } else { t.dim };
    let value_right = inner.right - if reveal { btn + p(12) } else { p(22) };
    ink.body(14.5, &value, RECT { left: inner.left + lw + p(16), right: value_right, ..inner }, color, DT_RIGHT);
    if reveal {
        let (glyph, color) = ("\u{E74D}", if armed { t.bad } else { t.dim });
        unsafe { side_button(ink, mem, r, inner.right, t, a.dpi, glyph, color) };
    } else {
        // an unfolded list points down
        ink.icon(13.0, if matches!(cmd, Cmd::BtScan(true)) { "\u{E70D}" } else { "\u{E76C}" }, inner, t.dim, DT_RIGHT);
    }
}
