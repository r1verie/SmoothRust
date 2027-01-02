//! Run, in place of the window of Windows, and no larger than that one: one line to type, what was typed before, and a way to
//! look for the file.
use crate::state::*;
use crate::ui::*;
use smooth_core::i18n::tr;

const W: f32 = 400.0;
const PAD: f32 = 14.0;
const HEAD: f32 = 26.0;
const FIELD: f32 = 38.0;
const BUTTON: f32 = 32.0;
const ROW: f32 = 32.0;
/// As many of the earlier lines are seen at once.
const MOST: usize = 7;

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let list = if st.ran_open { 8.0 + st.ran.len().min(MOST) as f32 * ROW } else { 0.0 };
    (W.min(ctx.w - 24.0), PAD + HEAD + FIELD + list + 12.0 + BUTTON + PAD)
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);
    ui.text(tr("Run"), a.cut_top(HEAD).inset(4.0, 0.0).offset(0.0, -3.0), 14.0, 600, c.text);
    let field = a.cut_top(FIELD);
    let mut line = field;
    let more = if st.ran.is_empty() { None } else { Some(line.cut_right(FIELD + 2.0)) };
    ui.field(line, Field::Run, tr("Program, folder, file or address"), Some(g::PROMPT), 13.5);
    if let Some(r) = more {
        let r = r.center(34.0, 34.0);
        let label = tr("Recent");
        ui.icon_button(r, if st.ran_open { g::UP } else { g::DOWN }, label, Act::RunList).tip = Some(label.into());
    }
    if st.ran_open {
        a.cut_top(8.0);
        let typed = st.draft(Field::Run);
        // The chosen one stays in sight.
        let at = st.ran.iter().position(|l| l == typed);
        let first = at.map_or(0, |i| (i + 1).saturating_sub(MOST));
        for (i, l) in st.ran.iter().enumerate().skip(first).take(MOST) {
            let r = a.cut_top(ROW);
            if at == Some(i) {
                ui.p.fill(r.inset(0.0, 2.0), 10.0, c.accent.alpha(0.22));
            }
            ui.spot(r.inset(0.0, 2.0), l, 10.0, Act::RunLine(l.clone(), false));
            let mut inner = r.inset(12.0, 0.0);
            ui.p.icon_mid(g::CLOCK, inner.cut_left(16.0), 12.5, c.faint);
            inner.cut_left(10.0);
            ui.text(l, inner, 13.0, 400, c.text);
        }
    }
    a.cut_top(12.0);
    let mut foot = a.cut_top(BUTTON);
    let typed = st.draft(Field::Run).trim().to_string();
    let w = ui.p.measure(tr("Open"), 13.0, 600) + 40.0;
    ui.button(foot.cut_right(w), None, tr("Open"), Kind::Primary, Act::RunLine(typed.clone(), false));
    foot.cut_right(8.0);
    let w = ui.p.measure(tr("Browse…"), 13.0, 600) + 36.0;
    ui.button(foot.cut_right(w), None, tr("Browse…"), Kind::Normal, Act::RunBrowse);
    let label = tr("Run as administrator");
    ui.icon_button(foot.cut_left(BUTTON), g::SHIELD, label, Act::RunLine(typed, true)).tip = Some(label.into());
}
