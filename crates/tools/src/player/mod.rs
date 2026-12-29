//! The player for films and sound, through Media Foundation (MFPlay), so whatever codecs Windows has: see `engine`.
//! The playlist is the file's folder, or what was dropped or loaded from an .m3u.
//! The window is painted by hand in the colours of the bar (draw.rs, theme.rs).
mod delete;
mod engine;
mod gdip;
mod icons;
mod layout;
mod media;
mod menus;
mod paint;
mod playlist;
mod state;
mod wndproc;

use crate::gui::*;
use media::{hand_over, open_all, title};
use std::path::PathBuf;
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

pub use state::{SOUNDS, VIDEOS};

pub const CLASS: &str = "SmoothPlayer";

/// The window, until it closes; one that is open takes the file instead. `icon`: see winrust_common::icons.
pub fn run(path: Option<PathBuf>, icon: u16) {
    if hand_over(path.as_deref()) {
        return;
    }
    unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
    ICON.store(icon, std::sync::atomic::Ordering::Relaxed);
    let _ = TITLE.set(title());
    gdip::start();
    state::load_vol();
    let h = window(CLASS, title(), 960, 640, wndproc::proc, MAIN, 0);
    if let Some(p) = path {
        open_all(h, vec![p]);
    }
    let key = |k: u8, id| (false, k as u16, id);
    crate::gui::run(h, &[
        (false, VK_LEFT, 40), (false, VK_RIGHT, 41), (false, VK_UP, 42), (false, VK_DOWN, 43), (false, VK_SPACE, 5), (true, b'O' as u16, 3),
        (false, VK_PRIOR, 4), (false, VK_NEXT, 6), (false, VK_F11, 21), (false, VK_ESCAPE, 25), (false, VK_MEDIA_PLAY_PAUSE, 5),
        key(b'F', 21), key(b'L', 22), key(b'M', 26), key(b'T', 27), key(b'G', 60), key(b'H', 61),
    ]);
}

#[cfg(test)]
mod tests {
    use super::playlist::{Shown, clock, folder_of, m3u, neighbour, srt, tick_repaints};
    use super::state::{TICKS, kept_volume};
    use std::path::PathBuf;

    #[test]
    fn the_end_of_a_file_follows_the_repeat_menu() {
        use super::playlist::{Repeat::*, after_end};
        assert_eq!([Off, File, List].map(|r| after_end(r, Some(0), 3, false)), [Some(1), Some(0), Some(1)]);
        assert_eq!([Off, File, List].map(|r| after_end(r, Some(2), 3, false)), [None, Some(0), Some(1)]);
        assert_eq!(after_end(Off, None, 0, false), None);
        // the film next to it was not asked for
        assert_eq!([Off, File, List].map(|r| after_end(r, Some(0), 3, true)), [None, Some(0), Some(1)]);
    }

    #[test]
    fn only_an_audible_volume_is_kept() {
        assert_eq!(kept_volume("35\r\n"), Some(0.35));
        assert_eq!(kept_volume("100"), Some(1.0));
        assert!(["", "0", "101", "-5", "loud"].iter().all(|s| kept_volume(s).is_none()));
    }

    #[test]
    fn a_folder_plays_in_the_order_explorer_shows() {
        use super::state::{CURRENT, Track, set_current, set_list};

        let d = std::env::temp_dir().join(format!("wr-player-order-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for n in ["Episode 10.mkv", "Episode 2.mkv", "episode 1.mkv", "cover.jpg"] { std::fs::write(d.join(n), "").unwrap(); }
        let file = d.join("Episode 2.mkv");
        let files = folder_of(&file);
        let names: Vec<_> = files.iter().map(|f| f.file_name().unwrap().to_string_lossy().into_owned()).collect();
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!(names, ["episode 1.mkv", "Episode 2.mkv", "Episode 10.mkv"]);
        set_current(&Track::file(file).unwrap());
        assert_eq!(CURRENT.get(), None);
        set_list(files);
        assert_eq!(CURRENT.get(), Some(1));
    }

    #[test]
    fn reads_subrip() {
        let cues = srt("1\r\n00:00:01,500 --> 00:00:02,000\r\n<i>Привет</i>\r\n{\\an8}мир\r\n\r\nbroken\r\n\r\n2\r\n01:00:00.000 --> 01:00:01.000 X1:10\r\nb");
        assert_eq!(cues, [(15 * TICKS / 10, 2 * TICKS, "Привет\r\nмир".to_string()), (3600 * TICKS, 3601 * TICKS, "b".to_string())]);
        assert!(srt("9999999999999999999:00:00,000 --> 1,0").is_empty());
        assert_eq!(srt("00:00:01,000 --> 00:00:02,000\nI <3 you\na <b>b</b>")[0].2, "I <3 you\r\na b");
    }

    #[test]
    fn current_row_tracks_file_and_list_changes() {
        use super::state::{CURRENT, Track, set_current, set_list};

        let list = |names: &[&str]| names.iter().map(|name| std::path::absolute(name).unwrap()).collect();
        set_list(list(&["a", "b", "b"]));
        set_current(&Track::file("b".into()).unwrap());
        assert_eq!(CURRENT.get(), Some(1));
        let pending = Track::row(2).unwrap();
        set_list(list(&["a"]));
        assert_eq!(CURRENT.get(), None);
        set_list(list(&["b", "a", "c"]));
        assert_eq!(CURRENT.get(), Some(0));
        set_current(&pending);
        assert_eq!(CURRENT.get(), Some(0));
        set_current(&Track::file("a".into()).unwrap());
        assert_eq!(CURRENT.get(), Some(1));
    }

    #[test]
    fn repeated_tracks_keep_their_rows_when_navigated_or_clicked() {
        use super::{layout::hit, state::{CURRENT, EMPTY_GEOM, LIST, Geom, Part, Track, r, set_current, set_list}};
        use crate::gui::px;

        let dir = PathBuf::from("relative-playlist-folder");
        set_list(m3u("a.wav\nb.wav\na.wav\nc.wav\n", &dir));
        let select = |row, name| {
            let track = Track::row(row).unwrap();
            assert_eq!(track.path, std::path::absolute(dir.join(name)).unwrap());
            set_current(&track);
            assert_eq!(CURRENT.get(), Some(row));
        };
        let step = |by, row, name| {
            let next = neighbour(LIST.with_borrow(Vec::len), CURRENT.get().unwrap(), by).unwrap();
            assert_eq!(next, row);
            select(next, name);
        };
        select(0, "a.wav");
        step(1, 1, "b.wav");
        step(1, 2, "a.wav");
        step(1, 3, "c.wav");
        step(1, 0, "a.wav");
        step(-1, 3, "c.wav");
        step(-1, 2, "a.wav");
        step(-1, 1, "b.wav");

        let g = Geom { playlist: r(0, 0, px(100), px(190)), list_shown: true, visible: 4, ..EMPTY_GEOM };
        let Part::Row(clicked) = hit(&g, 1, px(45) + 2 * px(32) + 1) else { panic!("expected a playlist row") };
        assert_eq!(clicked, 2);
        select(clicked, "a.wav");
        step(1, 3, "c.wav");
        set_current(&Track::file(dir.join("a.wav")).unwrap());
        assert_eq!(CURRENT.get(), Some(0));
    }

    #[test]
    fn the_speaker_is_a_button_of_its_own() {
        use super::{layout::hit, state::{EMPTY_GEOM, Geom, Part, r}};

        let g = Geom { vol_icon: r(100, 40, 130, 70), vol: r(136, 40, 220, 70), ..EMPTY_GEOM };
        assert!(hit(&g, 115, 55) == Part::Speaker);
        assert!(hit(&g, 180, 55) == Part::Volume);
        assert!(hit(&g, 90, 55) == Part::None);
        assert!(hit(&Geom { full: true, ..g }, 115, 55) == Part::None);
    }

    #[test]
    fn mute_comes_back_to_the_volume_from_before() {
        use super::state::{mute, set_vol, volume};

        set_vol(0.35);
        mute();
        assert_eq!(volume(), 0.0);
        mute();
        assert_eq!(volume(), 0.35);
        set_vol(-0.05); // turned down to nothing by hand
        mute();
        assert_eq!(volume(), 0.35);
        set_vol(1.05);
        assert_eq!(volume(), 1.0);
    }

    #[test]
    fn seeking_stops_at_the_ends() {
        use super::media::moved;

        let len = 100 * TICKS;
        assert_eq!(moved(50 * TICKS, len, 5), Some(0.55));
        assert_eq!(moved(2 * TICKS, len, -5), Some(0.0));
        assert_eq!(moved(98 * TICKS, len, 5), Some(1.0));
        assert_eq!(moved(0, 0, 5), None);
    }

    #[test]
    fn a_pointer_rests_until_it_moves() {
        use super::media::rested;

        let once = rested(((5, 5), 0), (5, 5));
        assert_eq!(once, ((5, 5), 1));
        assert_eq!(rested(once, (5, 5)), ((5, 5), 2));
        assert_eq!(rested(once, (6, 5)), ((6, 5), 0));
    }

    #[test]
    fn playlist_neighbours_and_parsing() {
        assert_eq!(neighbour(1, 0, 1), Some(0));
        assert_eq!(neighbour(3, 3, -1), None);
        assert_eq!(neighbour(0, 0, 1), None);
        assert_eq!(m3u("#EXTM3U\r\na.mp3\r\nhttp://x/y\r\n", std::path::Path::new("")), [std::path::absolute("a.mp3").unwrap()]);
        assert_eq!(clock(3723 * TICKS), "1:02:03");
    }

    #[test]
    fn timer_repaints_only_what_changed_on_screen() {
        let len = 600 * TICKS;
        let at = |pos: i64, playing| Shown::new(pos, len, (pos as f64 / len as f64) as f32, playing);
        let paused = at(90 * TICKS, false);
        assert!(!tick_repaints(Some(paused), paused, len, false, false));
        assert!(tick_repaints(None, paused, len, false, false));
        assert!(tick_repaints(Some(paused), at(90 * TICKS, true), len, false, false));
        assert!(tick_repaints(Some(paused), at(90 * TICKS + TICKS / 4, false), len, false, false)); // one timer step: the knob moved
        assert_eq!(Shown::new(TICKS, len, 0.5, false), Shown::new(2 * TICKS - 1, len, 0.5, false)); // the clock did not
        assert_ne!(Shown::new(TICKS, len, 0.5, false), Shown::new(TICKS, len + TICKS, 0.5, false));
        assert!(tick_repaints(Some(paused), paused, len, true, false));
        assert!(tick_repaints(Some(paused), paused, len, false, true));
        // never more than before: with no length, only subtitles and the open wait repaint
        assert!(!tick_repaints(None, paused, 0, false, false));
        assert!(tick_repaints(None, paused, 0, false, true));
    }

    #[test]
    fn trash_button_hit_requires_loaded_file_and_ignores_fullscreen() {
        use super::{layout::hit, state::{EMPTY_GEOM, Geom, Part, Track, clear_file, r, set_current}};

        let g = Geom { trash_btn: r(60, 40, 88, 68), vol_icon: r(96, 40, 122, 68), ..EMPTY_GEOM };
        clear_file();
        assert!(hit(&g, 74, 54) == Part::None);
        set_current(&Track::file(PathBuf::from("clip.mp4")).unwrap());
        assert!(hit(&g, 74, 54) == Part::Trash);
        assert!(hit(&g, 108, 54) == Part::Speaker);
        assert!(hit(&Geom { full: true, ..g }, 74, 54) == Part::None);
        clear_file();
    }

    #[test]
    fn delete_helpers_encode_paths_prompt_and_advance_playlist() {
        use super::delete::{confirm_text, double_null, next_after_remove};
        use std::path::Path;

        let abs = std::path::absolute("a.mp4").unwrap();
        let encoded = double_null(&abs).unwrap();
        assert!(encoded.ends_with(&[0, 0]));
        assert_eq!(PathBuf::from(String::from_utf16_lossy(&encoded[..encoded.len() - 2])), abs);
        assert!(double_null(Path::new("relative.mp4")).is_none());
        assert!(double_null(&std::path::absolute("a*.mp4").unwrap()).is_none());

        let video_msg = confirm_text(Path::new(r"C:\clips\clutch.mp4"));
        assert!(video_msg.contains("clutch.mp4"));
        let audio_msg = confirm_text(Path::new(r"C:\music\song.flac"));
        assert!(audio_msg.contains("song.flac"));
        assert_ne!(
            video_msg.replace("clutch.mp4", "{name}"),
            audio_msg.replace("song.flac", "{name}"),
        );

        let mut files = vec![PathBuf::from("a.mp4"), PathBuf::from("b.mp4"), PathBuf::from("a.mp4")];
        assert_eq!(next_after_remove(&mut files, Some(2), Path::new("a.mp4")), Some(1));
        assert_eq!(files, [PathBuf::from("a.mp4"), PathBuf::from("b.mp4")]);
        assert_eq!(next_after_remove(&mut files, Some(1), Path::new("missing.mp4")), Some(1));
        assert_eq!(next_after_remove(&mut files, Some(0), Path::new("a.mp4")), Some(0));
        assert_eq!(files, [PathBuf::from("b.mp4")]);
        assert_eq!(next_after_remove(&mut files, Some(0), Path::new("b.mp4")), None);
        assert!(files.is_empty());
    }

    #[test]
    fn a_file_with_nothing_in_it_is_no_film() {
        use super::{engine::State, media::ended_in_nothing};
        let of = |state, pos, len| ended_in_nothing(state, pos, len);
        assert!(of(State::Ended, 0, 0));
        assert!(!of(State::Ended, 5, 0) && !of(State::Ended, 0, 5) && !of(State::Loading, 0, 0));
    }

    #[test]
    fn subtitles_can_come_later() {
        use super::playlist::cue_at;
        let cues = srt("1\n00:00:01,000 --> 00:00:02,000\na\n\n2\n00:00:03,000 --> 00:00:04,000\nb");
        let at = |ms: i64, delay| cue_at(&cues, ms * (TICKS / 1000), delay);
        assert_eq!([at(1000, 0), at(1999, 0), at(2000, 0), at(3500, 0)], ["a", "a", "", "b"]);
        assert_eq!([at(1000, 250), at(1250, 250), at(2750, -250)], ["", "a", "b"]);
    }

    #[test]
    fn sound_and_picture_are_told_apart() {
        use super::playlist::{is_media, is_subtitles, is_video};
        let p = std::path::Path::new;
        assert_eq!([p("a.MKV"), p("a.flac"), p("a.xyz")].map(is_video), [true, false, true]);
        assert_eq!([p("a.MKV"), p("a.flac"), p("a.ts"), p("a")].map(is_media), [true, true, false, false]);
        assert_eq!([p("a.SRT"), p("a.txt")].map(is_subtitles), [true, false]);
    }

    #[test]
    fn a_narrow_window_keeps_its_controls_apart() {
        use super::{layout::controls, state::EMPTY_GEOM};
        use crate::gui::px;
        for width in [460, 699, 700, 1920] {
            let mut g = EMPTY_GEOM;
            controls(&mut g, px(width), px(340));
            let right = if width < 700 { g.vol_icon.left } else { g.trash_btn.left };
            assert!(g.open_btn.right < g.prev_btn.left && g.next_btn.right < right && g.vol_icon.right <= g.time.left, "{width}");
        }
    }
}
