use super::*;
use std::cell::Cell;
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;

// ---- list view (report mode) ----
pub fn list(parent: HWND, id: usize, cols: &[(&str, i32)]) -> HWND {
    let h = ctl(parent, "SysListView32", "", WS_TABSTOP | LVS_REPORT | LVS_SINGLESEL | LVS_SHOWSELALWAYS, WS_EX_CLIENTEDGE, id);
    send(h, LVM_SETEXTENDEDLISTVIEWSTYLE, 0, (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as isize);
    for (i, (name, width)) in cols.iter().enumerate() {
        let mut t = w(name);
        let mut c: LVCOLUMNW = unsafe { std::mem::zeroed() };
        c.mask = LVCF_TEXT | LVCF_WIDTH;
        c.cx = px(*width);
        c.pszText = t.as_mut_ptr();
        send(h, LVM_INSERTCOLUMNW, i, &c as *const _ as isize);
    }
    h
}

pub fn row(h: HWND, cells: &[&str]) {
    let at = send(h, LVM_GETITEMCOUNT, 0, 0) as i32;
    for (col, cell) in cells.iter().enumerate() {
        let mut t = w(cell);
        let mut it: LVITEMW = unsafe { std::mem::zeroed() };
        it.mask = LVIF_TEXT;
        it.iItem = at;
        it.iSubItem = col as i32;
        it.pszText = t.as_mut_ptr();
        send(h, if col == 0 { LVM_INSERTITEMW } else { LVM_SETITEMW }, 0, &it as *const _ as isize);
    }
}

pub fn clear(h: HWND) {
    send(h, LVM_DELETEALLITEMS, 0, 0);
}

pub fn selected(h: HWND) -> Option<usize> {
    let i = send(h, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as isize);
    (i >= 0).then_some(i as usize)
}

/// Selects `row` and scrolls to it.
pub fn select(h: HWND, row: usize) {
    let mut it: LVITEMW = unsafe { std::mem::zeroed() };
    (it.state, it.stateMask) = (LVIS_SELECTED | LVIS_FOCUSED, LVIS_SELECTED | LVIS_FOCUSED);
    send(h, LVM_SETITEMSTATE, row, &it as *const _ as isize);
    send(h, LVM_ENSUREVISIBLE, row, 0);
}

/// An arrow at the title of column `col`, the one the list is sorted by, and at no other.
pub fn sort_mark(list: HWND, col: usize, up: bool) {
    let header = send(list, LVM_GETHEADER, 0, 0) as HWND;
    for i in 0..send(header, HDM_GETITEMCOUNT, 0, 0).max(0) as usize {
        let mut it: HDITEMW = unsafe { std::mem::zeroed() };
        it.mask = HDI_FORMAT;
        send(header, HDM_GETITEMW, i, &mut it as *mut _ as isize);
        it.fmt &= !(HDF_SORTUP | HDF_SORTDOWN);
        if i == col {
            it.fmt |= if up { HDF_SORTUP } else { HDF_SORTDOWN };
        }
        send(header, HDM_SETITEMW, i, &it as *const _ as isize);
    }
}

/// Where the right-click menu of a list opens: at `lp`, a screen point, or under the selected row for -1 (the keyboard).
pub fn menu_point(list: HWND, lp: LPARAM) -> POINT {
    if lp as i32 != -1 {
        let (x, y) = crate::draw::point(lp);
        return POINT { x, y };
    }
    let mut pt = below_selected(list);
    unsafe { ClientToScreen(list, &mut pt) };
    pt
}

/// The lower left corner of the selected row, scrolled into view, in the list's own coordinates; its top left corner without one.
pub fn below_selected(list: HWND) -> POINT {
    let mut r: RECT = unsafe { std::mem::zeroed() };
    r.left = LVIR_LABEL as i32;
    let found = selected(list).is_some_and(|i| {
        send(list, LVM_ENSUREVISIBLE, i, 0);
        send(list, LVM_GETITEMRECT, i, &mut r as *mut _ as isize) != 0
    });
    if found { POINT { x: r.left, y: r.bottom } } else { POINT { x: 0, y: 0 } }
}

/// The notification code and source id of a WM_NOTIFY.
pub fn notification(lp: LPARAM) -> (usize, u32) {
    let n = unsafe { &*(lp as *const NMHDR) };
    (n.idFrom, n.code)
}

// ---- tree view ----
pub fn tree(parent: HWND, id: usize) -> HWND {
    ctl(parent, "SysTreeView32", "", WS_TABSTOP | TVS_HASBUTTONS | TVS_HASLINES | TVS_LINESATROOT | TVS_SHOWSELALWAYS, WS_EX_CLIENTEDGE, id)
}

/// `children` is a known flag or I_CHILDRENCALLBACK for a lazy tree. `parent` 0 = top level.
pub fn node(h: HWND, parent: HTREEITEM, label: &str, param: isize, children: impl Into<i32>) -> HTREEITEM {
    node_after(h, parent, TVI_LAST, label, param, children.into())
}

pub fn node_after(h: HWND, parent: HTREEITEM, after: HTREEITEM, label: &str, param: isize, children: i32) -> HTREEITEM {
    let mut t = w(label);
    let mut ins: TVINSERTSTRUCTW = unsafe { std::mem::zeroed() };
    ins.hParent = if parent == 0 { TVI_ROOT } else { parent };
    ins.hInsertAfter = after;
    let item = unsafe { &mut ins.Anonymous.item };
    item.mask = TVIF_TEXT | TVIF_PARAM | TVIF_CHILDREN;
    item.pszText = t.as_mut_ptr();
    item.lParam = param;
    item.cChildren = children;
    send(h, TVM_INSERTITEMW, 0, &ins as *const _ as isize) as HTREEITEM
}

pub fn tree_next(h: HWND, rel: u32, item: HTREEITEM) -> HTREEITEM {
    send(h, TVM_GETNEXTITEM, rel as usize, item) as HTREEITEM
}

pub fn tree_param(h: HWND, item: HTREEITEM) -> Option<isize> {
    let mut it: TVITEMW = unsafe { std::mem::zeroed() };
    it.mask = TVIF_PARAM;
    it.hItem = item;
    (item != 0 && send(h, TVM_GETITEMW, 0, &mut it as *mut _ as isize) != 0).then_some(it.lParam)
}

pub fn expand(h: HWND, item: HTREEITEM) {
    send(h, TVM_EXPAND, TVE_EXPAND as usize, item);
}

// ---- the commands of a window: a row of buttons under the title bar, the first ones open the menus ----
thread_local!(static COMMANDS: Cell<isize> = const { Cell::new(0) }); // the menu
const ROW: usize = 1000; // button ids: the menus
const QUICK: usize = ROW + 10; // and the commands

/// Makes the row. `quick`: the commands with a button of their own.
pub fn command_row_of(h: HWND, menus: &[(&str, &[Item])], quick: &[usize]) {
    let bar = menu(menus);
    COMMANDS.set(bar as isize);
    for (i, (title, _)) in menus.iter().enumerate() {
        set_kind(ctl(h, "BUTTON", &format!("{title}  \u{25BE}"), 0, 0, ROW + i), KIND_FLAT);
    }
    for &id in quick {
        let label = command_row(bar, id).0;
        set_kind(ctl(h, "BUTTON", label.split('\t').next().unwrap_or(""), 0, 0, QUICK + id), KIND_FLAT);
    }
}

/// Places the row at `y`; returns where it ends.
pub fn place_commands(h: HWND, quick: &[usize], y: i32) -> i32 {
    let mut x = px(6);
    let menus = unsafe { GetMenuItemCount(COMMANDS.get() as HMENU) }.max(0) as usize;
    for id in (ROW..ROW + menus).chain(quick.iter().map(|id| QUICK + id)) {
        let b = unsafe { GetDlgItem(h, id as i32) };
        let cx = text_width(b) + px(22);
        place(b, x, y, cx, px(26));
        x += cx + px(2);
    }
    x + px(4)
}

/// The command a button of the row stands for, asked with the menu when it is one of the first. The keyboard goes to `back`.
pub fn row_command(h: HWND, wp: WPARAM, back: HWND) -> Option<usize> {
    let id = (wp & 0xffff).checked_sub(ROW)?;
    let cmd = if id < QUICK - ROW {
        let menu = unsafe { GetSubMenu(COMMANDS.get() as HMENU, id as i32) };
        let mut r: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetWindowRect(GetDlgItem(h, (ROW + id) as i32), &mut r) };
        show_menu(h, menu, &commands_of(menu), POINT { x: r.left, y: r.bottom + px(2) }, None)
    } else {
        id + ROW - QUICK
    };
    unsafe { SetFocus(back) };
    (cmd != 0).then_some(cmd)
}

/// A right-click menu of these commands, 0 = a line. Returns the chosen one, or 0.
pub fn popup(h: HWND, ids: &[usize], pt: POINT) -> usize {
    show_menu(h, COMMANDS.get() as HMENU, ids, pt, None)
}

/// Is there one of these windows? It comes to the front then. An administrator's does not give way to one that is not.
pub fn already_open(class: &str) -> bool {
    let open = unsafe { FindWindowW(w(class).as_ptr(), std::ptr::null()) };
    let there = !open.is_null() && !winrust_common::proc::elevated();
    if there {
        winrust_common::fg::force_restore(open);
    }
    there
}

/// The name of the window, and whether it may change things.
pub fn admin_title(name: &str) -> String {
    if winrust_common::proc::elevated() { format!("{name} ({})", winrust_common::t!("администратор", "administrator")) } else { name.into() }
}

/// Starts this tool again as administrator and closes the window.
pub fn elevate(main: HWND) {
    let Ok(exe) = std::env::current_exe() else { return };
    let (verb, exe, args) = (w("runas"), w(&exe.to_string_lossy()), w(&winrust_common::launch::own_args("")));
    let code = unsafe { windows_sys::Win32::UI::Shell::ShellExecuteW(main, verb.as_ptr(), exe.as_ptr(), args.as_ptr(), std::ptr::null(), SW_SHOW) };
    if code as isize > 32 {
        unsafe { DestroyWindow(main) };
    }
}
