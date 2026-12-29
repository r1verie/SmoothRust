//! What can be turned off, one switch for each thing a person would name. The values are those of WinRust's debloat and Windows'
//! own. Not here: what does nothing on Windows Home, what takes a protection away, what stops programs from updating, and the
//! diagnostic services (the usage history of programs comes from them).

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Group {
    Privacy,
    Ads,
    Ai,
    Background,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Part {
    /// Key, value and the number that turns it off.
    Reg(&'static str, &'static str, u32),
    /// A service, and how it starts in a fresh Windows.
    Svc(&'static str, &'static str),
    /// Scheduled tasks whose path starts with this. They help, but do not decide whether the switch is on.
    Tasks(&'static str),
}

impl Part {
    /// The user's own part of the registry, except the policies in it, is the user's to write.
    pub(super) fn admin(self) -> bool {
        !matches!(self, Part::Reg(k, ..) if k.starts_with("HKCU") && !k.contains(r"\Policies\"))
    }
}

pub(super) struct Item {
    pub id: &'static str,
    pub group: Group,
    pub name: &'static str,
    pub note: &'static str,
    pub parts: Vec<Part>,
}

impl Item {
    pub(super) fn admin(&self) -> bool {
        self.parts.iter().any(|p| p.admin())
    }
}

pub(super) fn items() -> Vec<Item> {
    use Group::*;
    use Part::*;
    const CONTENT: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
    const SYSTEM: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows\System";
    const EDGE: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Edge";
    let item = |id, group, name, note, parts: &[Part]| Item { id, group, name, note, parts: parts.to_vec() };
    vec![
        item("telemetry", Privacy, t!("Меньше данных об использовании для Microsoft", "Less usage data to Microsoft"), t!("Сбор данных на минимуме. Достижения Xbox могут не засчитываться", "Data collection to the minimum. Xbox achievements may not register"), &[
            Reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\DataCollection", "AllowTelemetry", 0),
            Svc("DiagTrack", "auto"),
            Svc("dmwappushservice", "demand"),
            Tasks(r"\Microsoft\Windows\Application Experience\Microsoft Compatibility Appraiser"),
            Tasks(r"\Microsoft\Windows\Application Experience\ProgramDataUpdater"),
            Tasks(r"\Microsoft\Windows\Customer Experience Improvement Program\Consolidator"),
            Tasks(r"\Microsoft\Windows\Customer Experience Improvement Program\UsbCeip"),
            Tasks(r"\Microsoft\Windows\Feedback\Siuf\DmClient"),
        ]),
        item("errors", Privacy, t!("Без отчётов об ошибках", "No error reports"), t!("Сбои программ больше не отправляются в Microsoft", "Program crashes are no longer sent to Microsoft"), &[
            Svc("WerSvc", "demand"),
            Tasks(r"\Microsoft\Windows\Windows Error Reporting\QueueReporting"),
        ]),
        item("adid", Privacy, t!("Без рекламного идентификатора", "No advertising ID"), t!("Приложения не узнают вас для рекламы", "Apps cannot recognise you for ads"), &[
            Reg(r"HKCU\Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo", "Enabled", 0),
        ]),
        item("activity", Privacy, t!("Без журнала действий", "No activity history"), t!("Windows не запоминает, какие файлы и сайты вы открывали", "Windows does not keep which files and sites you opened"), &[
            Reg(SYSTEM, "EnableActivityFeed", 0),
            Reg(SYSTEM, "PublishUserActivities", 0),
        ]),
        item("feedback", Privacy, t!("Без запросов отзывов", "No feedback requests"), t!("Windows не спрашивает, как она вам", "Windows does not ask how you like it"), &[
            Reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\DataCollection", "DoNotShowFeedbackNotifications", 1),
        ]),
        item("promoted", Ads, t!("Без приложений, которых вы не просили", "No apps you did not ask for"), t!("Windows не ставит рекламируемые приложения сама", "Windows does not install promoted apps by itself"), &[
            Reg(CONTENT, "SilentInstalledAppsEnabled", 0),
            Reg(CONTENT, "PreInstalledAppsEnabled", 0),
            Reg(CONTENT, "OemPreInstalledAppsEnabled", 0),
        ]),
        item("suggestions", Ads, t!("Без советов и рекламы в «Пуске» и Параметрах", "No tips and ads in Start and Settings"), t!("И без предложений «завершить настройку» компьютера", "And no offers to \"finish setting up\" the computer"), &[
            Reg(CONTENT, "SystemPaneSuggestionsEnabled", 0),
            Reg(CONTENT, "SoftLandingEnabled", 0),
            Reg(CONTENT, "SubscribedContent-338388Enabled", 0),
            Reg(CONTENT, "SubscribedContent-338389Enabled", 0),
            Reg(CONTENT, "SubscribedContent-338393Enabled", 0),
            Reg(CONTENT, "SubscribedContent-353694Enabled", 0),
            Reg(CONTENT, "SubscribedContent-353696Enabled", 0),
            Reg(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", "Start_IrisRecommendations", 0),
            Reg(r"HKCU\Software\Microsoft\Windows\CurrentVersion\UserProfileEngagement", "ScoobeSystemSettingEnabled", 0),
        ]),
        item("lock", Ads, t!("Без подсказок на экране блокировки", "No tips on the lock screen"), t!("Картинка остаётся, тексты и ссылки на ней исчезают", "The picture stays, the texts and links on it go"), &[
            Reg(CONTENT, "RotatingLockScreenOverlayEnabled", 0),
            Reg(CONTENT, "SubscribedContent-338387Enabled", 0),
        ]),
        item("websearch", Ads, t!("Без интернета в поиске Windows", "No web results in Windows search"), t!("Поиск в «Пуске» находит только то, что есть на компьютере", "Search in Start finds only what is on the computer"), &[
            Reg(r"HKCU\Software\Policies\Microsoft\Windows\Explorer", "DisableSearchBoxSuggestions", 1),
        ]),
        item("recall", Ai, t!("Без снимков экрана Recall", "No Recall snapshots of the screen"), t!("Уже сделанные снимки Windows удалит, вернуть их нельзя", "Windows deletes the snapshots it has; they cannot be brought back"), &[
            Reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\WindowsAI", "DisableAIDataAnalysis", 1),
        ]),
        item("aiservice", Ai, t!("Служба ИИ Windows выключена", "Windows AI service off"), t!("Recall, Click to Do и другие функции Copilot+ перестанут работать", "Recall, Click to Do and other Copilot+ features stop working"), &[
            Svc("WSAIFabricSvc", "auto"),
        ]),
        item("edge", Background, t!("Edge работает, только когда открыт", "Edge runs only while it is open"), t!("Не загружается при входе. Edge напишет, что им управляет организация", "It does not load at sign-in. Edge will say your organization manages it"), &[
            Reg(EDGE, "StartupBoostEnabled", 0),
            Reg(EDGE, "BackgroundModeEnabled", 0),
        ]),
        item("sharing", Background, t!("Обновления не раздаются другим компьютерам", "Updates are not shared with other computers"), t!("Windows не отдаёт их через ваш интернет", "Windows does not send them over your connection"), &[
            Reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization", "DODownloadMode", 0),
        ]),
        item("delay", Background, t!("Автозапуск без задержки", "Startup programs without the delay"), t!("Windows не ждёт после входа, прежде чем их запустить", "Windows does not wait after sign-in before it starts them"), &[
            Reg(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Serialize", "StartupDelayInMSec", 0),
        ]),
        item("unused", Background, t!("Службы, которые почти никому не нужны", "Services hardly anyone uses"), t!("Факс, режим для магазинов и загруженные карты", "Fax, the shop demo and downloaded maps"), &[
            Svc("Fax", "demand"),
            Svc("RetailDemo", "demand"),
            Svc("MapsBroker", "delayed-auto"),
        ]),
        item("gamedvr", Background, t!("Без записи игр", "No game recording"), t!("Game Bar больше не снимает экран, и по кнопке тоже", "Game Bar no longer records, not even when you ask it to"), &[
            Reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\GameDVR", "AllowGameDVR", 0),
        ]),
        item("storeapps", Background, t!("Приложения из Store не работают в фоне", "Store apps do not run in the background"), t!("Закрытые мессенджеры не сообщат о новых сообщениях", "Messengers you closed will not tell you about new messages"), &[
            Reg(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\AppPrivacy", "LetAppsRunInBackground", 2),
        ]),
    ]
}
