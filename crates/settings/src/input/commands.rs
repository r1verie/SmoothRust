//! Command execution (`run_cmd`) and UI font picker helpers.

use super::*;

/// Arms `key` for a second click (or confirms it); another key replaces the armed one.
fn arm(armed: &mut Option<String>, key: &str) -> bool {
    let again = armed.as_deref() == Some(key);
    *armed = if again { None } else { Some(key.to_string()) };
    again
}

pub(crate) fn once_more(label: &str) -> bool {
    APP.with_borrow_mut(|a| arm(&mut a.armed, label))
}

/// What a click on an `Item` row does.
pub(crate) unsafe fn run_cmd(hwnd: HWND, label: &str, cmd: Cmd) {
    unsafe {
        let say = |m: String| {
            APP.with_borrow_mut(|a| a.msg = Some(m));
            SetTimer(hwnd, MSG_TIMER, MSG_MS, None);
        };
        match cmd {
            // destructive ones need a second click on the same row
            Cmd::Uninstall(c, _) => {
                if once_more(label) {
                    say(if ext::uninstall(&c) { tf!("Запущено удаление «{}»", "Uninstalling \"{}\"", ar: "جارٍ إلغاء تثبيت \"{}\"", ja: "「{}」をアンインストールしています", pt: "Desinstalando \"{}\"", zh: "正在卸载“{}”", es: "Desinstalando «{}»", de: "„{}“ wird deinstalliert", fr: "Désinstallation de « {} »", tr: "\"{}\" kaldırılıyor", tw: "正在解除安裝「{}」", uk: "Запущено видалення «{}»", pl: "Odinstalowywanie „{}”", label) } else { tf!("Не удалось запустить удаление «{}»", "Could not start uninstalling \"{}\"", ar: "تعذر بدء إلغاء تثبيت \"{}\"", ja: "「{}」のアンインストールを開始できませんでした", pt: "Não foi possível iniciar a desinstalação de \"{}\"", zh: "无法开始卸载“{}”", es: "No se pudo iniciar la desinstalación de «{}»", de: "Deinstallation von „{}“ konnte nicht gestartet werden", fr: "Impossible de démarrer la désinstallation de « {} »", tr: "\"{}\" kaldırma işlemi başlatılamadı", tw: "無法開始解除安裝「{}」", uk: "Не вдалося запустити видалення «{}»", pl: "Nie udało się rozpocząć odinstalowywania „{}”", label) });
                }
            }
            // never removes: a second click used to unpair the headset someone was trying to connect (#768)
            Cmd::BtDevice(id) => {
                APP.with_borrow_mut(|a| a.armed = None);
                let on = bt::connected(&id);
                bt::connect(id, label.to_string(), !on, ping);
            }
            Cmd::BtRemove(id) => {
                if once_more(&id) {
                    bt::unpair(id, ping);
                }
            }
            Cmd::CleanRun => {
                if once_more(label) {
                    clean::start(ping);
                    ping();
                }
            }
            // many drivers at once
            Cmd::Install(wu::Which::All) => {
                if once_more(label) {
                    wu::install(wu::Which::All, ping);
                    ping();
                }
            }
            c => {
                    APP.with_borrow_mut(|a| a.armed = None);
                match c {
                    Cmd::Vpn(v) => {
                        let name = v.name.clone();
                        if v.on {
                            std::thread::spawn(move || {
                                ext::hang_up(&name);
                                note(tf!("VPN «{}» отключён", "VPN \"{}\" disconnected", ar: "انقطع اتصال VPN \"{}\"", ja: "VPN「{}」を切断しました", pt: "VPN \"{}\" desconectada", zh: "VPN“{}”已断开", es: "VPN «{}» desconectada", de: "VPN „{}“ getrennt", fr: "VPN « {} » déconnecté", tr: "VPN \"{}\" bağlantısı kesildi", tw: "VPN「{}」已中斷連線", uk: "VPN «{}» відключено", pl: "Rozłączono VPN „{}”", name));
                            });
                        } else {
                            say(tf!("Подключение к «{}»…", "Connecting to \"{}\"…", ar: "جارٍ الاتصال بـ\"{}\"…", ja: "「{}」に接続中…", pt: "Conectando a \"{}\"…", zh: "正在连接“{}”…", es: "Conectando a «{}»…", de: "Verbindung mit „{}“ wird hergestellt …", fr: "Connexion à « {} »…", tr: "\"{}\" ağına bağlanılıyor…", tw: "正在連線至「{}”…", uk: "Підключення до «{}»…", pl: "Łączenie z „{}”…", name));
                            std::thread::spawn(move || note(ext::dial(&name, v.pbk.as_deref()).map_or_else(|e| e, |_| tf!("VPN «{}» подключён", "VPN \"{}\" connected", ar: "اتصل VPN \"{}\"", ja: "VPN「{}」に接続しました", pt: "VPN \"{}\" conectada", zh: "VPN“{}”已连接", es: "VPN «{}» conectada", de: "VPN „{}“ verbunden", fr: "VPN « {} » connecté", tr: "VPN \"{}\" bağlandı", tw: "VPN「{}」已連線", uk: "VPN «{}» підключено", pl: "Połączono VPN „{}”", name))));
                        }
                    }
                    Cmd::CleanTemp => {
                        ext::clean_temp(hwnd, || say(t!("Очистка…", "Cleaning…", ar: "جارٍ التنظيف…", ja: "クリーンアップ中…", pt: "Limpando…", zh: "正在清理…", es: "Limpiando…", de: "Bereinigung läuft …", fr: "Nettoyage…", tr: "Temizleniyor…", tw: "正在清理…", uk: "Очищення…", pl: "Czyszczenie…").into()), note);
                    }
                    Cmd::EmptyBin => {
                        if ext::empty_bin(hwnd) {
                            say(t!("Корзина очищена", "Recycle Bin emptied", ar: "أُفرغت سلة المحذوفات", ja: "ごみ箱を空にしました", pt: "Lixeira esvaziada", zh: "回收站已清空", es: "Papelera de reciclaje vaciada", de: "Papierkorb geleert", fr: "Corbeille vidée", tr: "Geri Dönüşüm Kutusu boşaltıldı", tw: "資源回收筒已清空", uk: "Кошик очищено", pl: "Opróżniono Kosz").into());
                        }
                    }
                    Cmd::BtPair(id) => bt::pair(id, ping),
                    Cmd::BtScan(_) => bt::unfold(ping_page),
                    Cmd::BtFiles(arg) => {
                        if std::process::Command::new("fsquirt.exe").arg(arg).spawn().is_err() {
                            say(t!("Мастер передачи файлов Bluetooth (fsquirt.exe) не найден", "The Bluetooth file transfer wizard (fsquirt.exe) was not found", ar: "لم يتم العثور على معالج نقل ملفات Bluetooth (fsquirt.exe)", ja: "Bluetooth ファイル転送ウィザード (fsquirt.exe) が見つかりません", pt: "O assistente de transferência de arquivos Bluetooth (fsquirt.exe) não foi encontrado", zh: "找不到蓝牙文件传输向导（fsquirt.exe）", es: "No se encontró el asistente de transferencia de archivos Bluetooth (fsquirt.exe)", de: "Der Bluetooth-Dateiübertragungs-Assistent (fsquirt.exe) wurde nicht gefunden", fr: "L’assistant de transfert de fichiers Bluetooth (fsquirt.exe) est introuvable", tr: "Bluetooth dosya aktarım sihirbazı (fsquirt.exe) bulunamadı", tw: "找不到藍牙檔案傳輸精靈（fsquirt.exe）", uk: "Майстер передавання файлів Bluetooth (fsquirt.exe) не знайдено", pl: "Nie znaleziono kreatora transferu plików Bluetooth (fsquirt.exe)").into());
                        }
                    }
                    Cmd::AppsSort => {
                        if let Ok(mut order) = APP_ORDER.lock() { *order = order.next(); }
                        ping();
                    }
                    Cmd::DisconnectWifi(n) => {
                        winrust_common::portal::clear();
                        if wifi::disconnect(&n.iface) {
                            say(tf!("Отключено от «{}»", "Disconnected from \"{}\"", ar: "تم قطع الاتصال بـ\"{}\"", ja: "「{}」から切断しました", pt: "Desconectado de \"{}\"", zh: "已断开与“{}”的连接", cs: "Odpojeno od sítě „{}“", es: "Desconectado de «{}»", de: "Von „{}“ getrennt", fr: "Déconnecté de « {} »", tr: "\"{}\" bağlantısı kesildi", tw: "已中斷與「{}」的連線", ko: "\"{}\"에서 연결이 끊어졌습니다", uk: "Відключено від «{}»", pl: "Rozłączono z siecią „{}”", n.ssid));
                        } else {
                            say(tf!("Не удалось отключиться от «{}»", "Could not disconnect from \"{}\"", ar: "تعذر قطع الاتصال بـ\"{}\"", ja: "「{}」から切断できませんでした", pt: "Não foi possível desconectar de \"{}\"", zh: "无法断开与“{}”的连接", cs: "Nepodařilo se odpojit od sítě „{}“", es: "No se pudo desconectar de «{}»", de: "Trennung von „{}“ nicht möglich", fr: "Impossible de se déconnecter de « {} »", tr: "\"{}\" bağlantısı kesilemedi", tw: "無法中斷與「{}」的連線", ko: "\"{}\"과(와)의 연결을 끊을 수 없습니다", uk: "Не вдалося відключитися від «{}»", pl: "Nie udało się rozłączyć z siecią „{}”", n.ssid));
                        }
                    }
                    Cmd::Portal => {
                        if !winrust_common::portal::open_current() {
                            say(t!("Не удалось открыть страницу входа", "Could not open the login page", ar: "تعذّر فتح صفحة تسجيل الدخول", ja: "ログイン ページを開けませんでした", pt: "Não foi possível abrir a página de login", zh: "无法打开登录页面", cs: "Nepodařilo se otevřít přihlašovací stránku", es: "No se pudo abrir la página de inicio de sesión", de: "Anmeldeseite konnte nicht geöffnet werden", fr: "Impossible d’ouvrir la page de connexion", tr: "Giriş sayfası açılamadı", tw: "無法開啟登入頁面", ko: "로그인 페이지를 열 수 없습니다", uk: "Не вдалося відкрити сторінку входу", pl: "Nie udało się otworzyć strony logowania").into());
                        }
                    }
                    Cmd::ControlApplet(applet) => {
                        if !winrust_common::launch::program(applet) {
                            say(tf!("Не удалось открыть {}", "Could not open {}", ar: "تعذّر فتح {}", ja: "{} を開けませんでした", pt: "Não foi possível abrir {}", zh: "无法打开 {}", es: "No se pudo abrir {}", de: "{} konnte nicht geöffnet werden", fr: "Impossible d’ouvrir {}", tr: "{} açılamadı", tw: "無法開啟 {}", ko: "{}을(를) 열 수 없습니다", uk: "Не вдалося відкрити {}", pl: "Nie udało się otworzyć {}", applet));
                        }
                    }
                    Cmd::NativeSettings(uri) => winrust_common::settings::open_native(uri),
                    Cmd::AdapterStatus(guid, up) => {
                        if !net::status::open(hwnd, &guid, up) {
                            say(t!("Не удалось открыть состояние адаптера", "Could not open adapter status", ar: "تعذّر فتح حالة المحوّل", ja: "アダプターの状態を開けませんでした", pt: "Não foi possível abrir o status do adaptador", zh: "无法打开适配器状态", cs: "Nepodařilo se otevřít stav adaptéru", es: "No se pudo abrir el estado del adaptador", de: "Adapterstatus konnte nicht geöffnet werden", fr: "Impossible d’ouvrir l’état de la carte", tr: "Bağdaştırıcı durumu açılamadı", tw: "無法開啟介面卡狀態", ko: "어댑터 상태를 열 수 없습니다", uk: "Не вдалося відкрити стан адаптера", pl: "Nie udało się otworzyć stanu karty").into());
                        }
                    }
                    Cmd::Check => {
                        wu::check(ping);
                        ping();
                    }
                    Cmd::Install(which) => {
                        wu::install(which, ping);
                        ping();
                    }
                    Cmd::DebloatPick(id) => debloat::pick(id),
                    Cmd::DebloatBack => debloat::pick_all_back(),
                    Cmd::DebloatApply => {
                        debloat::apply(ping);
                        ping();
                    }
                    Cmd::CleanPick(id) => clean::pick(&id),
                    Cmd::CleanLook => {
                        clean::look(ping);
                        ping();
                    }
                    Cmd::PickUpdate(id) => wu::pick(&id),
                    Cmd::PickAllUpdates => wu::pick_all(),
                    Cmd::Wallpaper => backdrop::choose(hwnd),
                    Cmd::WallFolder => wall::gallery::choose(hwnd),
                    Cmd::WallAll => wall::gallery::toggle_all(),
                    Cmd::WallSet(path) => wall::gallery::set(path),
                    Cmd::LockWallpaper => wall::lock::choose(hwnd),
                    Cmd::LockFromDesktop => wall::lock::set_from_desktop(),
                    Cmd::WallpaperSite(url) => wall::link::open_site(url),
                    Cmd::WindowsPage(uri) => winrust_common::settings::open_native(uri),
                    Cmd::DefaultApps(app, _) => default_apps::open(app),
                    Cmd::Defender(args) => security::defender(args.iter().map(|a| a.to_string()).collect()),
                    Cmd::ScanFolder => {
                        if let Some(folder) = sys::pick_folder_from(hwnd, None) {
                            security::defender(["-Scan", "-ScanType", "3", "-File"].iter().map(|a| a.to_string()).chain([folder]).collect());
                        }
                    }
                    Cmd::DefenderUri(uri) => security::open_uri(hwnd, uri),
                    Cmd::Reveal(path) => {
                        if !reveal(&path) {
                            say(t!("Не удалось открыть проводник", "Could not open File Explorer", ar: "تعذر فتح مستكشف الملفات", ja: "エクスプローラーを開けませんでした", pt: "Não foi possível abrir o Explorador de Arquivos", zh: "无法打开文件资源管理器", es: "No se pudo abrir el Explorador de archivos", de: "Datei-Explorer konnte nicht geöffnet werden", fr: "Impossible d’ouvrir l’Explorateur de fichiers", tr: "Dosya Gezgini açılamadı", tw: "無法開啟檔案總管", ko: "파일 탐색기를 열 수 없습니다", uk: "Не вдалося відкрити Провідник", pl: "Nie udało się otworzyć Eksploratora plików").into());
                        }
                    }
                    Cmd::Uninstall(..) | Cmd::CleanRun | Cmd::BtDevice(_) | Cmd::BtRemove(_) => {}
                }
            }
        }
        refresh_page(hwnd);
    }
}

/// Shows a file where folders open: in our file manager, or in Explorer.
fn reveal(path: &str) -> bool {
    REVEAL.get().map_or_else(|| winrust_common::launch::explorer_select(path), |show| { show(path); true })
}

#[cfg(test)]
mod tests {
    use super::arm;

    #[test]
    fn a_second_click_confirms_only_the_same_key() {
        let mut armed = None;
        assert!(!arm(&mut armed, "a.mp4"));
        assert_eq!(armed.as_deref(), Some("a.mp4"));
        assert!(!arm(&mut armed, "b.mp4"), "another row disarms the first and arms itself");
        assert_eq!(armed.as_deref(), Some("b.mp4"));
        assert!(arm(&mut armed, "b.mp4"), "the same row confirms");
        assert_eq!(armed, None);
        assert!(!arm(&mut armed, "b.mp4"), "it starts over");
    }
}

