//! The Clean-up page: what can go from the drive of Windows, how it goes, and what comes of it. After WinRust's rs-du (see
//! licenses/winrust), with other habits: nothing is touched before it was shown and picked, only leftovers are picked from the
//! start, a program that runs keeps its cache, and the user's own files go to the Recycle Bin.
//! What belongs to Windows is cleaned by a helper with administrator rights that knows words, not paths (system.rs).
use crate::*;
use std::{
    collections::HashMap,
    env, fs,
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};
use winrust_common::mft::human;

mod paths;
mod system;
mod walk;

pub(crate) use system::run_cli;
use paths::{leftovers, linked, size_of, subdirs, wipe};

/// From harmless to "only you can know".
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Kind {
    Junk,
    Cache,
    Own,
}

/// How it goes away.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum How {
    /// The old entries of these folders.
    Old,
    /// Everything in these folders.
    Wipe,
    /// The folders themselves.
    Remove,
    /// To the Recycle Bin.
    Recycle,
    /// The Recycle Bin is emptied.
    Bin,
    /// A word for the helper with administrator rights.
    Windows(&'static str),
}

#[derive(Clone, Debug)]
struct Item {
    id: String, // stays the same when the page looks again
    kind: Kind,
    how: How,
    name: String,
    note: String,
    paths: Vec<PathBuf>,
    /// None: only an administrator can tell.
    bytes: Option<u64>,
    /// The programs that use it, by file name.
    apps: &'static [&'static str],
}

struct State {
    busy: Option<&'static str>,
    found: Option<Vec<Item>>,
    /// What the user said about an item; the others have what `picked` gives them.
    said: Option<HashMap<String, bool>>,
    note: String,
}

static STATE: Mutex<State> = Mutex::new(State { busy: None, found: None, said: None, note: String::new() });

/// Less is not worth a row.
const CRUMBS: u64 = 1 << 20;

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

impl State {
    fn picked(&self, i: &Item) -> bool {
        // what takes Windows' question or minutes is not picked from the start
        let start = i.kind == Kind::Junk && !matches!(i.how, How::Windows(_));
        self.said.as_ref().and_then(|s| s.get(&i.id)).copied().unwrap_or(start)
    }

    fn chosen(&self) -> Vec<Item> {
        self.found.iter().flatten().filter(|i| self.picked(i)).cloned().collect()
    }
}

/// The places programs leave their junk. Those that do not exist are dropped, so what is not installed costs nothing.
fn places(var: impl Fn(&str) -> Option<PathBuf>) -> Vec<Item> {
    // a variable that is missing, or not a full path, gives no places at all
    let var = |k: &str| var(k).filter(|p| p.is_absolute());
    let (local, roam, home) = (var("LOCALAPPDATA"), var("APPDATA"), var("USERPROFILE"));
    let at = |b: &Option<PathBuf>, rel: &[&str]| -> Vec<PathBuf> { b.iter().flat_map(|b| rel.iter().map(move |r| b.join(r))).collect() };
    let mut v = vec![];
    let mut add = |id: &str, kind, how, name: &str, note: &str, paths: Vec<PathBuf>, apps| {
        v.push(Item { id: id.into(), kind, how, name: name.into(), note: note.into(), paths, bytes: None, apps });
    };
    add("temp", Kind::Junk, How::Old, t!("Временные файлы", "Temporary files", ar: "الملفات المؤقتة", ja: "一時ファイル", pt: "Arquivos temporários", zh: "临时文件", es: "Archivos temporales", de: "Temporäre Dateien", fr: "Fichiers temporaires", tr: "Geçici dosyalar", tw: "暫存檔", uk: "Тимчасові файли", pl: "Pliki tymczasowe"), t!("Остались от программ и установщиков: старше двух дней и не с этого запуска Windows", "Left by programs and installers: older than two days, and not from this start of Windows"), var("TEMP").into_iter().collect(), &[]);
    add("dumps", Kind::Junk, How::Old, t!("Отчёты об ошибках и дампы падений", "Error reports and crash dumps", ar: "تقارير الأخطاء وملفات تفريغ الأعطال", ja: "エラーレポートとクラッシュダンプ", pt: "Relatórios de erros e despejos de falhas", zh: "错误报告和崩溃转储", es: "Informes de errores y volcados de bloqueo", de: "Fehlerberichte und Absturzabbilder", fr: "Rapports d’erreurs et vidages sur incident", tr: "Hata raporları ve çökme dökümleri", tw: "錯誤報告與損毀傾印", uk: "Звіти про помилки та дампи збоїв", pl: "Raporty o błędach i zrzuty awaryjne"), t!("Данные о сбоях программ для разработчиков. Вам они не нужны.", "Program crash data for developers. You do not need it.", ar: "بيانات أعطال البرامج للمطوّرين. لا تحتاجها.", ja: "開発者向けのプログラムのクラッシュデータです。通常は不要です。", pt: "Dados de falhas de programas para desenvolvedores. Você não precisa deles.", zh: "供开发者使用的程序崩溃数据。你不需要它。", es: "Datos de bloqueos de programas para sus desarrolladores. No los necesitas.", de: "Absturzdaten von Programmen für Entwickler. Sie brauchen sie nicht.", fr: "Données de plantage des programmes destinées aux développeurs. Vous n’en avez pas besoin.", tr: "Geliştiriciler için program çökme verileri. Bunlara ihtiyacın yok.", tw: "供開發人員使用的程式當機資料。您不需要這些檔案。", uk: "Дані про збої програм для розробників. Вам вони не потрібні.", pl: "Dane o awariach programów dla programistów. Nie są Ci potrzebne."), at(&local, &["CrashDumps", "Microsoft/Windows/WER/ReportArchive", "Microsoft/Windows/WER/ReportQueue"]), &[]);
    add("inet", Kind::Junk, How::Old, t!("Кеш интернета Windows", "Windows internet cache", ar: "ذاكرة Windows المؤقتة للإنترنت", ja: "Windows のインターネット キャッシュ", pt: "Cache de internet do Windows", zh: "Windows 互联网缓存", es: "Caché de internet de Windows", de: "Windows-Internet-Cache", fr: "Cache Internet de Windows", tr: "Windows internet önbelleği", tw: "Windows 網際網路快取", uk: "Кеш інтернету Windows", pl: "Internetowa pamięć podręczna Windows"), t!("Временные копии страниц и картинок для системных программ.", "Temporary copies of pages and images for system programs.", ar: "نسخ مؤقتة من الصفحات والصور لبرامج النظام.", ja: "システム プログラム用のページと画像の一時コピーです。", pt: "Cópias temporárias de páginas e imagens para programas do sistema.", zh: "系统程序使用的页面和图片临时副本。", es: "Copias temporales de páginas e imágenes para programas del sistema.", de: "Temporäre Kopien von Seiten und Bildern für Systemprogramme.", fr: "Copies temporaires de pages et d’images utilisées par les programmes système.", tr: "Sistem programları için sayfa ve resimlerin geçici kopyaları.", tw: "系統程式使用的網頁與圖片暫存複本。", uk: "Тимчасові копії сторінок і зображень для системних програм.", pl: "Tymczasowe kopie stron i obrazów dla programów systemowych."), at(&local, &["Microsoft/Windows/INetCache"]), &[]);

    let web = t!("Копии страниц и картинок. Пароли, закладки и история остаются.", "Copies of pages and images. Passwords, bookmarks and history stay.");
    for (id, name, rel, apps) in [
        ("chrome", "Google Chrome", "Google/Chrome/User Data", &["chrome.exe"][..]),
        ("edge", "Microsoft Edge", "Microsoft/Edge/User Data", &["msedge.exe"]),
        ("brave", "Brave", "BraveSoftware/Brave-Browser/User Data", &["brave.exe"]),
        ("yandex", t!("Яндекс Браузер", "Yandex Browser", ar: "Yandex Browser", ja: "Yandex ブラウザー", pt: "Yandex Browser", zh: "Yandex 浏览器", es: "Yandex Browser", fr: "Navigateur Yandex", tw: "Yandex 瀏覽器", uk: "Яндекс Браузер", de: "Yandex Browser", pl: "Yandex Browser"), "Yandex/YandexBrowser/User Data", &["browser.exe"]),
    ] {
        let profiles = local.iter().flat_map(|l| subdirs(&l.join(rel), |n| n == "Default" || n.starts_with("Profile ")));
        let paths = profiles.flat_map(|p| ["Cache/Cache_Data", "Code Cache", "GPUCache"].map(|c| p.join(c))).collect();
        add(id, Kind::Cache, How::Wipe, name, web, paths, apps);
    }
    let firefox = local.iter().flat_map(|l| subdirs(&l.join("Mozilla/Firefox/Profiles"), |_| true)).map(|p| p.join("cache2")).collect();
    add("firefox", Kind::Cache, How::Wipe, "Firefox", web, firefox, &["firefox.exe"]);
    add("telegram", Kind::Cache, How::Wipe, t!("Telegram: кеш медиа", "Telegram: media cache", ar: "Telegram: ذاكرة الوسائط المؤقتة", ja: "Telegram: メディア キャッシュ", pt: "Telegram: cache de mídia", zh: "Telegram：媒体缓存", es: "Telegram: caché multimedia", de: "Telegram: Medien-Cache", fr: "Telegram : cache des médias", tr: "Telegram: medya önbelleği", tw: "Telegram：媒體快取", uk: "Telegram: кеш медіа", pl: "Telegram: pamięć podręczna multimediów"), t!("Картинки и видео из чатов. Скачаются снова, когда откроете чат.", "Pictures and videos from chats. They download again when you open a chat.", ar: "الصور ومقاطع الفيديو من المحادثات. تُنزّل مجددًا عند فتح محادثة.", ja: "チャットの画像と動画です。チャットを開くと再ダウンロードされます。", pt: "Fotos e vídeos dos chats. Eles são baixados de novo ao abrir um chat.", zh: "聊天中的图片和视频。打开聊天时会重新下载。", es: "Fotos y videos de los chats. Se vuelven a descargar al abrir un chat.", de: "Bilder und Videos aus Chats. Sie werden erneut heruntergeladen, wenn Sie einen Chat öffnen.", fr: "Images et vidéos des discussions. Elles seront retéléchargées à l’ouverture d’une discussion.", tr: "Sohbetlerdeki resim ve videolar. Sohbeti açınca yeniden indirilir.", tw: "聊天中的圖片與影片。開啟聊天室時會重新下載。", uk: "Зображення та відео з чатів. Завантажаться знову, коли відкриєте чат.", pl: "Zdjęcia i filmy z czatów. Pobiorą się ponownie po otwarciu czatu."), at(&roam, &["Telegram Desktop/tdata/user_data/media_cache", "Telegram Desktop/tdata/user_data/cache"]), &["Telegram.exe"]);
    add("discord", Kind::Cache, How::Wipe, "Discord", t!("Кеш картинок и интерфейса. Создастся заново.", "Image and UI cache. It will be recreated.", ar: "ذاكرة الصور وواجهة المستخدم المؤقتة. سيُعاد إنشاؤها.", ja: "画像と UI のキャッシュです。再作成されます。", pt: "Cache de imagens e da interface. Será recriado.", zh: "图片和界面缓存。会自动重建。", es: "Caché de imágenes y de la interfaz. Se volverá a crear.", de: "Bild- und Oberflächen-Cache. Er wird neu erstellt.", fr: "Cache des images et de l’interface. Il sera recréé.", tr: "Resim ve arayüz önbelleği. Yeniden oluşturulur.", tw: "圖片與介面快取。系統會自動重建。", uk: "Кеш зображень та інтерфейсу. Створиться заново.", pl: "Pamięć podręczna obrazów i interfejsu. Zostanie odtworzona."), at(&roam, &["discord/Cache", "discord/Code Cache", "discord/GPUCache"]), &["Discord.exe"]);
    add("vscode", Kind::Cache, How::Wipe, "Visual Studio Code", t!("Кеш редактора. Создастся заново.", "Editor cache. It will be recreated.", ar: "ذاكرة المحرّر المؤقتة. سيُعاد إنشاؤها.", ja: "エディターのキャッシュです。再作成されます。", pt: "Cache do editor. Será recriado.", zh: "编辑器缓存。会自动重建。", es: "Caché del editor. Se volverá a crear.", de: "Editor-Cache. Er wird neu erstellt.", fr: "Cache de l’éditeur. Il sera recréé.", tr: "Editör önbelleği. Yeniden oluşturulur.", tw: "編輯器快取。系統會自動重建。", uk: "Кеш редактора. Створиться заново.", pl: "Pamięć podręczna edytora. Zostanie odtworzona."), at(&roam, &["Code/Cache", "Code/CachedData", "Code/GPUCache", "Code/Code Cache"]), &["Code.exe"]);
    add("shaders", Kind::Cache, How::Wipe, t!("Кеш шейдеров видеокарты (NVIDIA, AMD, DirectX)", "GPU shader cache (NVIDIA, AMD, DirectX)", ar: "ذاكرة تظليل GPU المؤقتة (NVIDIA, AMD, DirectX)", ja: "GPU シェーダー キャッシュ (NVIDIA、AMD、DirectX)", pt: "Cache de shaders da GPU (NVIDIA, AMD, DirectX)", zh: "GPU 着色器缓存（NVIDIA、AMD、DirectX）", es: "Caché de sombreadores de la GPU (NVIDIA, AMD, DirectX)", de: "GPU-Shader-Cache (NVIDIA, AMD, DirectX)", fr: "Cache des nuanceurs GPU (NVIDIA, AMD, DirectX)", tr: "GPU shader önbelleği (NVIDIA, AMD, DirectX)", tw: "GPU 著色器快取（NVIDIA、AMD、DirectX）", uk: "Кеш шейдерів відеокарти (NVIDIA, AMD, DirectX)", pl: "Pamięć podręczna shaderów GPU (NVIDIA, AMD, DirectX)"), t!("Игры пересоберут его сами, первый запуск игры может чуть подтормаживать.", "Games rebuild it themselves, the first launch of a game may stutter a little.", ar: "تعيد الألعاب بناءها بنفسها، وقد يتقطّع أول تشغيل للعبة قليلًا.", ja: "ゲームが自動的に再構築します。ゲームの初回起動時に少しカクつくことがあります。", pt: "Os jogos o recriam sozinhos; a primeira abertura de um jogo pode engasgar um pouco.", zh: "游戏会自行重建，首次启动游戏时可能略有卡顿。", es: "Los juegos la reconstruyen solos; el primer inicio de un juego puede dar algunos tirones.", de: "Spiele bauen ihn selbst neu auf, der erste Start eines Spiels kann etwas ruckeln.", fr: "Les jeux le reconstruisent eux-mêmes ; leur premier démarrage peut être légèrement saccadé.", tr: "Oyunlar bunu yeniden oluşturur; ilk açılışta kısa takılmalar olabilir.", tw: "遊戲會自行重建，首次啟動遊戲時可能會稍微頓一下。", uk: "Ігри перезберуть його самі, перший запуск гри може трохи пригальмовувати.", pl: "Gry same ją odbudują; pierwsze uruchomienie gry może się lekko przycinać."),
        [at(&local, &["NVIDIA/DXCache", "NVIDIA/GLCache", "D3DSCache", "AMD/DxCache", "AMD/DxcCache"]), at(&home, &["AppData/LocalLow/NVIDIA/PerDriverVersion/DXCache"])].concat(), &[]);
    add("steam", Kind::Cache, How::Wipe, t!("Steam: кеш браузера", "Steam: browser cache", ar: "Steam: ذاكرة المتصفح المؤقتة", ja: "Steam: ブラウザー キャッシュ", pt: "Steam: cache do navegador", zh: "Steam：浏览器缓存", es: "Steam: caché del navegador", de: "Steam: Browser-Cache", fr: "Steam : cache du navigateur", tr: "Steam: tarayıcı önbelleği", tw: "Steam：瀏覽器快取", uk: "Steam: кеш браузера", pl: "Steam: pamięć podręczna przeglądarki"), t!("Кеш встроенного браузера Steam. Игры не затрагиваются.", "Cache of Steam's built-in browser. Games are not touched.", ar: "ذاكرة التخزين المؤقت لمتصفح Steam المدمج. لا تُمسّ الألعاب.", ja: "Steam 内蔵ブラウザーのキャッシュです。ゲームには影響しません。", pt: "Cache do navegador integrado do Steam. Os jogos não são afetados.", zh: "Steam 内置浏览器的缓存。不会影响游戏。", es: "Caché del navegador integrado de Steam. No se tocan los juegos.", de: "Cache des in Steam eingebauten Browsers. Spiele bleiben unberührt.", fr: "Cache du navigateur intégré à Steam. Les jeux ne sont pas concernés.", tr: "Steam'in yerleşik tarayıcısının önbelleği. Oyunlara dokunulmaz.", tw: "Steam 內建瀏覽器的快取。不會影響遊戲檔案。", uk: "Кеш вбудованого браузера Steam. Ігри не зачіпаються.", pl: "Pamięć podręczna wbudowanej przeglądarki Steam. Gry pozostają nienaruszone."), at(&local, &["Steam/htmlcache"]), &["steam.exe", "steamwebhelper.exe"]);
    add("packages", Kind::Cache, How::Wipe, t!("Кеши программистов (cargo, npm, pip, NuGet)", "Developer caches (cargo, npm, pip, NuGet)", ar: "ذاكرات المطوّرين المؤقتة (cargo, npm, pip, NuGet)", ja: "開発者向けキャッシュ (cargo、npm、pip、NuGet)", pt: "Caches de desenvolvedor (cargo, npm, pip, NuGet)", zh: "开发者缓存（cargo、npm、pip、NuGet）", es: "Cachés de desarrollo (cargo, npm, pip, NuGet)", de: "Entwickler-Caches (cargo, npm, pip, NuGet)", fr: "Caches de développement (cargo, npm, pip, NuGet)", tr: "Geliştirici önbellekleri (cargo, npm, pip, NuGet)", tw: "開發人員快取（cargo、npm、pip、NuGet）", uk: "Кеші розробників (cargo, npm, pip, NuGet)", pl: "Pamięci podręczne programistów (cargo, npm, pip, NuGet)"), t!("Скачанные пакеты. Загрузятся снова при следующей сборке.", "Downloaded packages. They download again on the next build.", ar: "الحزم المنزّلة. تُنزّل مجددًا عند البناء التالي.", ja: "ダウンロード済みのパッケージです。次回のビルドで再ダウンロードされます。", pt: "Pacotes baixados. Eles são baixados de novo na próxima compilação.", zh: "已下载的软件包。下次构建时会重新下载。", es: "Paquetes descargados. Se vuelven a descargar en la próxima compilación.", de: "Heruntergeladene Pakete. Sie werden beim nächsten Build erneut heruntergeladen.", fr: "Paquets téléchargés. Ils seront téléchargés à nouveau à la prochaine compilation.", tr: "İndirilen paketler. Sonraki derlemede yeniden indirilir.", tw: "已下載的套件。下次建置時會重新下載。", uk: "Завантажені пакети. Завантажаться знову під час наступної збірки.", pl: "Pobrane pakiety. Pobiorą się ponownie przy następnej kompilacji."),
        [at(&home, &[".cargo/registry/cache", ".cargo/registry/src"]), at(&local, &["npm-cache", "pip/cache", "NuGet/v3-cache"]), at(&roam, &["npm-cache"])].concat(), &["cargo.exe", "node.exe", "pip.exe"]);
    v
}

/// What the Recycle Bin holds, of one drive ("C:\\") or of all.
fn bin_bytes(root: Option<&str>) -> Option<u64> {
    use windows_sys::Win32::UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW};
    let root = root.map(wide);
    let mut q = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..unsafe { std::mem::zeroed() } };
    let ok = unsafe { SHQueryRecycleBinW(root.as_ref().map_or(null(), |r| r.as_ptr()), &mut q) } >= 0;
    ok.then_some(q.i64Size.max(0) as u64)
}

fn bin() -> Item {
    let bytes = bin_bytes(None).unwrap_or(0);
    let note = t!("Файлы, которые вы уже удалили. Они удаляются навсегда", "Files you have already deleted. They are gone for good");
    Item { id: "bin".into(), kind: Kind::Own, how: How::Bin, name: t!("Корзина", "Recycle Bin", ar: "سلة المحذوفات", ja: "ごみ箱", pt: "Lixeira", zh: "回收站", es: "Papelera de reciclaje", de: "Papierkorb", fr: "Corbeille", tr: "Geri Dönüşüm Kutusu", tw: "資源回收筒", ko: "휴지통", uk: "Кошик", pl: "Kosz").into(), note: note.into(), paths: vec![], bytes: Some(bytes), apps: &[] }
}

fn measure(i: &Item) -> Option<u64> {
    match i.how {
        How::Old => Some(i.paths.iter().flat_map(|p| leftovers(p)).map(|p| size_of(&p)).sum()),
        How::Bin => bin().bytes,
        How::Windows(_) => i.bytes,
        _ => Some(i.paths.iter().map(|p| size_of(p)).sum()),
    }
}

fn look_now() -> Vec<Item> {
    let mut v = places(|k| env::var_os(k).map(PathBuf::from));
    for i in &mut v {
        i.paths.retain(|p| p.is_dir() && !linked(p));
        i.bytes = measure(i);
    }
    v.push(bin());
    v.extend(system::items());
    if let Some(home) = env::var_os("USERPROFILE").map(PathBuf::from).filter(|h| h.is_absolute()) {
        v.extend(walk::items(&home, Path::new(&winrust_common::launch::downloads_dir())));
    }
    v.retain(|i| i.bytes.is_none_or(|b| b >= CRUMBS));
    v.sort_by_key(|i| (i.kind, std::cmp::Reverse(i.bytes)));
    v
}

fn job(what: &'static str, done: fn(), work: impl FnOnce() + Send + 'static) {
    if with(|s| s.busy.replace(what).inspect(|&b| s.busy = Some(b)).is_some()) {
        return; // one thing at a time
    }
    std::thread::spawn(move || {
        work();
        with(|s| s.busy = None);
        done();
    });
}

/// Looks at everything. Only reads.
pub(crate) fn look(done: fn()) {
    job(t!("Смотрю, что можно убрать…", "Looking at what can go…"), done, || {
        let found = look_now();
        with(|s| s.found = Some(found));
    });
}

/// The page opens: it looks, unless it already has.
pub(crate) fn open(done: fn()) {
    if with(|s| s.found.is_none()) {
        look(done);
    }
}

pub(crate) fn pick(id: &str) {
    with(|s| {
        if let Some(now) = s.found.iter().flatten().find(|i| i.id == id).map(|i| s.picked(i)) {
            s.said.get_or_insert_default().insert(id.into(), !now);
        }
    });
}

/// Does one of these run?
fn running(apps: &[&str]) -> bool {
    !apps.is_empty() && winrust_common::proc::list().iter().any(|(_, n)| apps.iter().any(|a| n.eq_ignore_ascii_case(a)))
}

/// Cleans what is picked.
pub(crate) fn start(done: fn()) {
    let list = with(|s| s.chosen());
    if list.is_empty() {
        return;
    }
    job(t!("Очистка…", "Cleaning up…"), done, move || {
        let note = clean(list);
        let found = look_now();
        with(|s| {
            (s.found, s.note) = (Some(found), note);
            s.said = None; // the next clean-up is picked anew
        });
    });
}

fn log_file() -> Option<PathBuf> {
    winrust_common::home::local().map(|d| PathBuf::from(d).join("clean-log.txt"))
}

/// The bin first: what is thrown into it now has to stay in it.
fn in_order(mut list: Vec<Item>) -> Vec<Item> {
    list.sort_by_key(|i| (i.how != How::Bin, matches!(i.how, How::Windows(_))));
    list
}

fn clean(list: Vec<Item>) -> String {
    let (mut freed, mut binned, mut left, mut log, mut words) = (0u64, 0u64, vec![], vec![], vec![]);
    for i in in_order(list) {
        if running(i.apps) {
            left.push(tf!("{} (сначала закройте программу)", "{} (close the program first)", i.name));
            continue;
        }
        if let How::Windows(word) = i.how {
            words.push(word);
            log.push(i.name);
            continue;
        }
        let before = i.bytes.unwrap_or(0);
        for p in i.paths.iter().filter(|p| !linked(p)) { // again: the look may be minutes old
            match i.how {
                How::Old => leftovers(p).iter().for_each(|q| paths::remove(q)),
                How::Wipe => wipe(p),
                How::Remove if walk::still(p) => paths::remove(p),
                How::Recycle => drop(recycle(p)),
                _ => {}
            }
        }
        if i.how == How::Bin {
            empty_bin();
        }
        let after = measure(&i).unwrap_or(0);
        let gone = before.saturating_sub(after);
        *(if i.how == How::Recycle { &mut binned } else { &mut freed }) += gone;
        if gone < CRUMBS.min(before) {
            left.push(if i.how == How::Recycle { tf!("{} (не помещается в корзину или занят)", "{} (no room in the Recycle Bin, or in use)", i.name) } else { i.name.clone() });
        }
        log.push(format!("{:>10}  {}  {}", human(gone), i.name, i.paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("; ")));
    }
    if !words.is_empty() {
        let free = drive().0;
        let args: Vec<String> = [system::FLAG].into_iter().chain(words).map(String::from).collect();
        match crate::net::run_elevated_args(&args) {
            Some(true) => freed += drive().0.saturating_sub(free),
            _ => left.push(t!("файлы Windows", "the files of Windows").into()),
        }
    }
    write_log(&log);
    summary(freed, binned, &left)
}

fn summary(freed: u64, binned: u64, left: &[String]) -> String {
    let mut s = tf!("Освобождено: {}", "Freed: {}", human(freed));
    if binned > 0 {
        s += &tf!(". В корзину: {}, место вернётся, когда она будет очищена", ". To the Recycle Bin: {}; the space is back once it is emptied", human(binned));
    }
    if !left.is_empty() {
        s += &tf!(". Не тронуто: {}", ". Left alone: {}", left.join(", "));
    }
    s
}

fn write_log(lines: &[String]) {
    use std::io::Write;
    let Some(file) = log_file() else { return };
    if let Ok(mut f) = fs::OpenOptions::new().append(true).create(true).open(file) {
        let t = unsafe {
            let mut t = std::mem::zeroed();
            windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
            t
        };
        let _ = writeln!(f, "{:04}-{:02}-{:02} {:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute);
        for l in lines {
            let _ = writeln!(f, "{l}");
        }
    }
}

/// Is there room for the file in the Recycle Bin of its drive? A full one lets go of its oldest files for good, and what is
/// larger than all of it is deleted at once. Unknown counts as no.
fn fits(p: &Path) -> bool {
    let room = || {
        let root = p.to_str()?.get(..3).filter(|r| r.ends_with(":\\"))?;
        let mut name = [0u16; 64]; // \\?\Volume{guid}\
        if unsafe { windows_sys::Win32::Storage::FileSystem::GetVolumeNameForVolumeMountPointW(wide(root).as_ptr(), name.as_mut_ptr(), name.len() as u32) } == 0 {
            return None;
        }
        let name = String::from_utf16_lossy(&name);
        let key = format!(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{}", &name[name.find('{')?..=name.find('}')?]);
        let dword = |n| winrust_common::reg::get_dword(&key, n);
        room_for(size_of(p), bin_bytes(Some(root))?, dword("MaxCapacity")?, dword("NukeOnDelete")).then_some(())
    };
    room().is_some()
}

fn room_for(file: u64, held: u64, megabytes: u32, nuke: Option<u32>) -> bool {
    nuke.unwrap_or(0) == 0 && file.saturating_add(held) <= u64::from(megabytes) << 20
}

/// To the Recycle Bin, or not at all.
fn recycle(p: &Path) -> bool {
    use windows_sys::Win32::UI::Shell::{FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW, SHFileOperationW};
    if !fits(p) {
        return false;
    }
    let from: Vec<u16> = p.to_string_lossy().encode_utf16().chain([0, 0]).collect();
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    (op.wFunc, op.pFrom) = (FO_DELETE, from.as_ptr());
    op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | FOF_WANTNUKEWARNING) as u16;
    unsafe { SHFileOperationW(&mut op) == 0 && op.fAnyOperationsAborted == 0 }
}

fn empty_bin() {
    use windows_sys::Win32::UI::Shell::{SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW};
    unsafe { SHEmptyRecycleBinW(null_mut(), null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND) };
}

/// Free and total bytes of the drive of Windows.
fn drive() -> (u64, u64) {
    let root = env::var("SystemDrive").unwrap_or_else(|_| "C:".into()) + "\\";
    let (mut free, mut total) = (0, 0);
    unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(wide(&root).as_ptr(), &mut free, &mut total, null_mut()) };
    (free, total)
}

pub(crate) fn rows() -> Vec<Row> {
    with(|s| rows_of(s, drive()))
}

fn rows_of(s: &State, (free, total): (u64, u64)) -> Vec<Row> {
    let mut rows = vec![
        Row::Header(title().into()),
        Row::Info(t!("Свободно", "Free").into(), tf!("{} из {}", "{} of {}", human(free), human(total))),
    ];
    if !s.note.is_empty() {
        rows.push(Row::Info(t!("Прошлая очистка", "Last clean-up").into(), s.note.clone()));
    }
    if let Some(busy) = s.busy {
        rows.push(Row::Info(busy.into(), String::new()));
        return rows;
    }
    let chosen = s.chosen();
    let sum = chosen.iter().filter_map(|i| i.bytes).sum();
    if !chosen.is_empty() {
        let size = if chosen.iter().any(|i| i.bytes.is_none()) { tf!("{} и больше", "{} or more", human(sum)) } else { human(sum) };
        let row = Row::Item(t!("Убрать выбранное", "Clean up what is picked").into(), size, Cmd::CleanRun);
        let fate = if chosen.iter().all(|i| i.how == How::Recycle) { t!("Уйдёт в корзину", "Goes to the Recycle Bin") } else if chosen.iter().any(|i| i.how == How::Recycle) { t!("Удаляется навсегда; давно забытые файлы уйдут в корзину", "Deleted for good; the forgotten files go to the Recycle Bin") } else { t!("Удаляется навсегда", "Deleted for good") };
        rows.push(Row::Hint(Box::new(row), fate.into()));
    }
    rows.push(Row::Item(t!("Посмотреть заново", "Look again").into(), String::new(), Cmd::CleanLook));
    if let Some(log) = log_file().filter(|f| f.is_file()) {
        rows.push(Row::Item(t!("Что было убрано", "What was cleaned").into(), String::new(), Cmd::Reveal(log.to_string_lossy().into())));
    }
    let Some(found) = &s.found else { return rows };
    for (kind, head) in [
        (Kind::Junk, t!("Не нужно никому", "Leftovers nobody needs")),
        (Kind::Cache, t!("Появится снова: сначала всё чуть медленнее", "Comes back by itself, a little slower at first")),
        (Kind::Own, t!("Решать только вам", "Only you can know")),
    ] {
        let mut group = found.iter().filter(|i| i.kind == kind).peekable();
        if group.peek().is_some() {
            rows.push(Row::Header(head.into()));
            rows.extend(group.map(|i| {
                let size = i.bytes.map_or_else(|| t!("размер неизвестен", "size unknown").into(), human);
                Row::Hint(Box::new(Row::Optional(Cmd::CleanPick(i.id.clone()), format!("{}  ·  {size}", i.name), s.picked(i))), i.note.clone())
            }));
        }
    }
    rows
}

pub(crate) fn title() -> &'static str {
    t!("Очистка диска", "Clean-up", ar: "تنظيف القرص", ja: "ディスクのクリーンアップ", pt: "Limpeza de disco", zh: "磁盘清理", es: "Limpieza", de: "Bereinigung", fr: "Nettoyage", tr: "Temizlik", tw: "磁碟清理", ko: "디스크 정리", uk: "Очищення диска", pl: "Oczyszczanie dysku")
}

#[cfg(test)]
mod tests;
