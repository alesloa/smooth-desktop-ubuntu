//! What slows the computer down right now, in words. Made of one reading, so that all of it can be tested.
use super::items::gb;
use crate::data::{Proc, Snapshot, State};
use crate::suspect;
use crate::sys::process::around;
use smooth_kit::fmt::{number, rate, size};
use smooth_kit::{t, tf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grade {
    Good,
    Note,
    Bad,
}
/// What a hint is about: it stays in its row while its numbers change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum About {
    Nothing,
    Load(String),
    Full,
    Hot,
    Saver,
    Drivers,
    Memory,
    Swap,
    Disk(String),
    Slow(String),
    Net,
    Stuck,
    Odd,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Hint {
    pub about: About,
    pub grade: Grade,
    pub title: String,
    pub text: String,
    /// The process to look at.
    pub pid: Option<u32>,
}

/// All processes of an app, or of one program.
pub struct Group<'a> {
    pub key: &'a str,
    pub all: Vec<&'a Proc>,
}
impl Group<'_> {
    pub fn name(&self) -> &str {
        self.all.iter().find_map(|p| p.app_name.as_deref()).unwrap_or(&self.all[0].name)
    }
    fn avg(&self) -> f32 {
        self.all.iter().map(|p| p.avg).sum()
    }
    pub fn cpu(&self) -> f32 {
        self.all.iter().map(|p| p.cpu).sum()
    }
    pub fn mem(&self) -> u64 {
        self.all.iter().map(|p| p.mem).sum()
    }
    fn net(&self) -> f64 {
        self.all.iter().filter_map(|p| p.net).sum()
    }
    fn disk(&self) -> f64 {
        self.all.iter().filter_map(|p| p.disk).sum()
    }
    /// The one of them that has the most of it.
    fn most(&self, by: impl Fn(&Proc) -> f64) -> Option<u32> {
        self.all.iter().max_by(|a, b| by(a).total_cmp(&by(b))).map(|p| p.pid)
    }
}
pub fn groups(s: &Snapshot) -> Vec<Group<'_>> {
    let mut at = std::collections::HashMap::new();
    let mut out: Vec<Group> = vec![];
    for p in &s.procs {
        let key = p.app.as_deref().unwrap_or(&p.name);
        let n = *at.entry(key).or_insert(out.len());
        if n == out.len() {
            out.push(Group { key, all: vec![] });
        }
        out[n].all.push(p);
    }
    out
}
fn most<'a, 'b>(all: &'b [Group<'a>], by: impl Fn(&Group) -> f64) -> Option<(&'b Group<'a>, f64)> {
    all.iter().map(|g| (g, by(g))).max_by(|a, b| a.1.total_cmp(&b.1)).filter(|x| x.1 > 0.0)
}
fn percent(v: f32) -> String {
    format!("{}%", number(v.into(), 0))
}

/// `saver`: the power profile that saves energy is on.
pub fn hints(s: &Snapshot, saver: bool) -> Vec<Hint> {
    let mut out: Vec<Hint> = vec![];
    let mut add = |about, grade, title: String, text: String, pid| out.push(Hint { about, grade, title, text, pid });
    let all = groups(s);

    // What was busy and has come to rest slows nothing down; and we are busy ourselves while the window opens.
    let own = std::process::id();
    let mut busy: Vec<&Group> = all.iter().filter(|g| g.avg() >= 8.0 && g.cpu() >= g.avg() / 4.0 && !g.all.iter().any(|p| p.pid == own)).collect();
    busy.sort_by(|a, b| b.avg().total_cmp(&a.avg()));
    for g in busy.iter().take(3) {
        add(
            About::Load(g.key.into()),
            if g.avg() >= 40.0 { Grade::Bad } else { Grade::Note },
            tf!("«{}» занимает процессор", "{} keeps the processor busy", de: "{} beschäftigt den Prozessor", es: "{} ocupa el procesador", fr: "{} occupe le processeur", pl: "{} zajmuje procesor", ja: "{} がプロセッサを使っています", zh: "{} 正在占用处理器", g.name()),
            tf!("В среднем {} за последние 30 с, сейчас {}. Всё остальное получает меньше.", "{} on average over the last 30 s, {} now. All others get less of it.", de: "Im Schnitt {} in den letzten 30 s, jetzt {}. Für alle anderen bleibt weniger.", es: "De media {} en los últimos 30 s, ahora {}. Los demás reciben menos.", fr: "En moyenne {} sur les 30 dernières secondes, {} maintenant. Les autres en ont moins.", pl: "Średnio {} w ciągu ostatnich 30 s, teraz {}. Dla innych zostaje mniej.", ja: "直近 30 秒の平均は {}、現在は {} です。ほかのアプリの分が減ります。", zh: "最近 30 秒平均 {}，当前 {}。其他程序得到的更少。", percent(g.avg()), percent(g.cpu())),
            g.most(|p| p.avg.into()),
        );
    }
    if s.cpu.load > 90.0 {
        add(
            About::Full,
            Grade::Bad,
            t!("Процессор занят почти полностью", "The processor has almost nothing left", de: "Der Prozessor ist fast ausgelastet", es: "El procesador está casi al límite", fr: "Le processeur est presque saturé", pl: "Procesor jest prawie w pełni zajęty", ja: "プロセッサにほとんど余裕がありません", zh: "处理器几乎满载").into(),
            tf!("Сейчас {}. Окна отвечают позже, видео может дёргаться.", "{} now. Windows answer late and videos may stutter.", de: "Jetzt {}. Fenster reagieren verzögert, Videos können ruckeln.", es: "Ahora {}. Las ventanas responden tarde y los vídeos pueden ir a saltos.", fr: "{} maintenant. Les fenêtres répondent tard et les vidéos peuvent saccader.", pl: "Teraz {}. Okna reagują z opóźnieniem, a wideo może się zacinać.", ja: "現在 {}。ウィンドウの反応が遅れ、動画がカクつくことがあります。", zh: "当前 {}。窗口响应变慢，视频可能卡顿。", percent(s.cpu.load)),
            None,
        );
    }
    if let Some(c) = s.cpu.temp.filter(|c| *c >= 95.0) {
        add(
            About::Hot,
            Grade::Bad,
            t!("Процессор горячий", "The processor is hot", de: "Der Prozessor ist heiß", es: "El procesador está caliente", fr: "Le processeur est chaud", pl: "Procesor jest gorący", ja: "プロセッサが高温です", zh: "处理器过热").into(),
            tf!("{} °C. Чтобы остыть, он может работать медленнее. Освободите решётки и проверьте вентилятор.", "{} °C. It may slow itself down to cool off. Clear the air vents and check the fan.", de: "{} °C. Er drosselt sich womöglich, um abzukühlen. Halte die Lüftungsschlitze frei und prüfe den Lüfter.", es: "{} °C. Puede bajar su velocidad para enfriarse. Despeja las rejillas y revisa el ventilador.", fr: "{} °C. Il peut ralentir pour refroidir. Dégagez les aérations et vérifiez le ventilateur.", pl: "{} °C. Może zwalniać, żeby ostygnąć. Odsłoń otwory wentylacyjne i sprawdź wentylator.", ja: "{} °C。冷やすために速度を落とすことがあります。通気口をふさがず、ファンを確認してください。", zh: "{} °C。它可能会降速散热。请清理通风口并检查风扇。", number(c.into(), 0)),
            None,
        );
    }
    if saver && s.cpu.load > 50.0 {
        add(
            About::Saver,
            Grade::Note,
            t!("Включена экономия энергии", "Power saving is on", de: "Der Energiesparmodus ist an", es: "El ahorro de energía está activado", fr: "L’économie d’énergie est activée", pl: "Włączone jest oszczędzanie energii", ja: "省電力がオンです", zh: "节能模式已开启").into(),
            t!("Процессор работает вполсилы, а дел сейчас много. Профиль питания можно сменить выше.", "The processor holds back while there is a lot to do. You can change the power profile above.", de: "Der Prozessor hält sich zurück, obwohl viel zu tun ist. Das Energieprofil lässt sich oben ändern.", es: "El procesador se contiene aunque hay mucho que hacer. Puedes cambiar el perfil de energía arriba.", fr: "Le processeur se retient alors qu’il y a beaucoup à faire. Le profil d’alimentation se change ci-dessus.", pl: "Procesor się ogranicza, choć jest dużo pracy. Profil zasilania można zmienić powyżej.", ja: "処理が多いのにプロセッサが抑えられています。電源プロファイルは上で変更できます。", zh: "任务很多，但处理器受到限制。可在上方更改电源配置文件。").into(),
            None,
        );
    }
    if s.cpu.irq >= 5.0 {
        add(
            About::Drivers,
            Grade::Note,
            tf!("Драйверы занимают {} процессора", "Drivers take {} of the processor", de: "Treiber brauchen {} des Prozessors", es: "Los controladores ocupan el {} del procesador", fr: "Les pilotes prennent {} du processeur", pl: "Sterowniki zajmują {} procesora", ja: "ドライバーがプロセッサの {} を使っています", zh: "驱动程序占用了 {} 的处理器", percent(s.cpu.irq)),
            t!("Обычно меньше 2%. Из-за этого трещит звук и дёргается мышь. Чаще всего виновата сеть, звук, видеокарта или USB-устройство: отключайте по одному.", "Less than 2% is usual. Sound can crackle and the mouse can stutter. Most often it is the network, the sound, the graphics or a USB device: unplug them one by one.", de: "Üblich sind unter 2 %. Der Ton kann knacken und die Maus ruckeln. Meist liegt es am Netzwerk, am Ton, an der Grafik oder an einem USB-Gerät: Trenne sie nacheinander.", es: "Lo normal es menos del 2 %. El sonido puede crepitar y el ratón ir a saltos. Suele ser la red, el sonido, los gráficos o un dispositivo USB: desconéctalos uno por uno.", fr: "Moins de 2 % est habituel. Le son peut grésiller et la souris saccader. C’est souvent le réseau, le son, la carte graphique ou un périphérique USB : débranchez-les un par un.", pl: "Zwykle jest to mniej niż 2%. Dźwięk może trzeszczeć, a mysz się zacinać. Najczęściej winna jest sieć, dźwięk, grafika lub urządzenie USB: odłączaj je po kolei.", ja: "通常は 2% 未満です。音が途切れたり、マウスがかくつくことがあります。多くはネットワーク、サウンド、グラフィックス、USB 機器が原因です。1 つずつ外してみてください。", zh: "通常低于 2%。声音可能有杂音，鼠标可能卡顿。多半是网络、声音、显卡或 USB 设备：请逐个断开。").into(),
            None,
        );
    }

    let m = &s.mem;
    let used = if m.total > 0 { 100.0 * m.used as f32 / m.total as f32 } else { 0.0 };
    if used >= 80.0 {
        let mut by: Vec<&Group> = all.iter().collect();
        by.sort_by_key(|g| std::cmp::Reverse(g.mem()));
        let top: Vec<String> = by.iter().take(3).map(|g| format!("{} ({})", g.name(), size(g.mem()))).collect();
        add(
            About::Memory,
            if used >= 92.0 { Grade::Bad } else { Grade::Note },
            tf!("Память занята на {}", "Memory is {} full", de: "Der Arbeitsspeicher ist zu {} voll", es: "La memoria está al {}", fr: "La mémoire est pleine à {}", pl: "Pamięć jest zajęta w {}", ja: "メモリの {} を使用中", zh: "内存已用 {}", percent(used)),
            tf!("Больше всего у: {}. Закройте то, что не нужно.", "The most is with {}. Close what you do not need.", de: "Am meisten haben: {}. Schließe, was du nicht brauchst.", es: "Los que más usan: {}. Cierra lo que no necesites.", fr: "Les plus gourmands : {}. Fermez ce dont vous n’avez pas besoin.", pl: "Najwięcej mają: {}. Zamknij to, czego nie potrzebujesz.", ja: "多く使っているもの: {}。不要なものを閉じてください。", zh: "占用最多的是：{}。请关闭不需要的程序。", top.join(", ")),
            by.first().and_then(|g| g.most(|p| p.mem as f64)),
        );
    }
    // A little in there is normal: what nobody has asked for in days.
    if m.swap_total > 0 && m.swap_used > m.swap_total / 2 && m.swap_used > 1 << 30 && used >= 60.0 {
        let zram = m.zram > 0;
        add(
            About::Swap,
            Grade::Note,
            t!("Часть программ вынесена из памяти", "Parts of programs had to leave memory", de: "Teile von Programmen mussten den Speicher verlassen", es: "Partes de los programas han salido de la memoria", fr: "Des parties de programmes ont dû quitter la mémoire", pl: "Części programów musiały opuścić pamięć", ja: "プログラムの一部がメモリから追い出されています", zh: "部分程序内容已移出内存").into(),
            if zram {
                tf!("В подкачке {}, часть сжата в памяти. Вернуться в давно не открытое окно можно не сразу.", "{} are in swap, some of it packed in memory. A window that you have not used for a while takes a moment to come back.", de: "{} sind im Swap, ein Teil gepackt im Speicher. Ein lange nicht benutztes Fenster braucht einen Moment.", es: "{} en el intercambio, parte comprimida en la memoria. Una ventana sin usar tarda un momento en volver.", fr: "{} dans le swap, en partie compressés en mémoire. Une fenêtre inutilisée met un moment à revenir.", pl: "W wymianie jest {}, część spakowana w pamięci. Dawno nieużywane okno wraca po chwili.", ja: "スワップに {} あり、一部はメモリ内で圧縮されています。しばらく使っていないウィンドウは戻るまで少し待ちます。", zh: "交换空间中有 {}，部分压缩在内存里。久未使用的窗口需要片刻才能恢复。", gb(m.swap_used))
            } else {
                tf!("В подкачке на диске {}. Диск намного медленнее памяти, поэтому всё ждёт его.", "{} are in swap on the disk. The disk is much slower than memory, and everything waits for it.", de: "{} liegen im Swap auf dem Datenträger. Er ist viel langsamer als der Speicher, und alles wartet darauf.", es: "{} están en el intercambio del disco. El disco es mucho más lento que la memoria y todo espera por él.", fr: "{} sont dans le swap sur le disque. Le disque est bien plus lent que la mémoire, et tout l’attend.", pl: "W wymianie na dysku jest {}. Dysk jest dużo wolniejszy od pamięci i wszystko na niego czeka.", ja: "ディスクのスワップに {} あります。ディスクはメモリよりずっと遅く、全体がそれを待ちます。", zh: "磁盘交换空间中有 {}。磁盘比内存慢得多，一切都要等它。", gb(m.swap_used))
            },
            None,
        );
    }

    for d in &s.disks {
        let io = d.read + d.write;
        let name = if d.model.is_empty() { &d.id } else { &d.model };
        if d.response > 50.0 && d.active > 50.0 {
            add(
                About::Slow(d.id.clone()),
                Grade::Bad,
                tf!("Диск «{}» отвечает медленно", "The disk {} answers slowly", de: "Der Datenträger {} antwortet langsam", es: "El disco {} responde lento", fr: "Le disque {} répond lentement", pl: "Dysk {} odpowiada powoli", ja: "ディスク {} の応答が遅くなっています", zh: "磁盘 {} 响应缓慢", name),
                tf!("{} мс на запрос, у SSD обычно несколько. На HDD это бывает; у SSD проверьте здоровье и свободное место.", "{} ms for each request; an SSD usually takes a few. A hard disk is like that at times. For an SSD, check its health and its free space.", de: "{} ms je Anfrage, eine SSD braucht sonst wenige. Bei einer Festplatte kommt das vor. Bei einer SSD prüfe Zustand und freien Platz.", es: "{} ms por petición; un SSD suele tardar unos pocos. En un disco duro pasa a veces. En un SSD, revisa su estado y el espacio libre.", fr: "{} ms par requête ; un SSD en met quelques-unes. Un disque dur fait parfois cela. Pour un SSD, vérifiez son état et l’espace libre.", pl: "{} ms na żądanie, SSD zwykle potrzebuje kilku. Dysk twardy czasem tak ma. Dla SSD sprawdź stan i wolne miejsce.", ja: "1 回の要求に {} ms かかっています (SSD は通常数 ms)。HDD ではよくあることです。SSD の場合は状態と空き容量を確認してください。", zh: "每次请求 {} 毫秒，SSD 通常只需几毫秒。机械硬盘有时如此；若是 SSD，请检查健康状况和可用空间。", number(d.response.into(), 0)),
                None,
            );
        } else if d.active > 90.0 || io > 150.0 * 1_048_576.0 {
            let by = most(&all, |g| g.disk()).filter(|x| x.1 > 1e6);
            let text = match &by {
                Some((g, n)) => {
                    tf!("{} чтения и записи, больше всего у «{}» ({}). Программы и файлы открываются дольше.", "{} read and written, the most by {} ({}). Programs and files open later.", de: "{} gelesen und geschrieben, am meisten von {} ({}). Programme und Dateien öffnen sich später.", es: "{} leídos y escritos, sobre todo por {} ({}). Los programas y archivos tardan más en abrirse.", fr: "{} lus et écrits, surtout par {} ({}). Les programmes et fichiers s’ouvrent plus tard.", pl: "{} odczytu i zapisu, najwięcej: {} ({}). Programy i pliki otwierają się wolniej.", ja: "読み書きは {}、最も多いのは {} ({}) です。プログラムやファイルを開くのが遅くなります。", zh: "读写 {}，最多的是 {}（{}）。程序和文件打开变慢。", rate(io), g.name(), rate(*n))
                }
                None => {
                    tf!("{} чтения и записи. Программы и файлы открываются дольше.", "{} read and written. Programs and files open later.", de: "{} gelesen und geschrieben. Programme und Dateien öffnen sich später.", es: "{} leídos y escritos. Los programas y archivos tardan más en abrirse.", fr: "{} lus et écrits. Les programmes et fichiers s’ouvrent plus tard.", pl: "{} odczytu i zapisu. Programy i pliki otwierają się wolniej.", ja: "読み書きは {} です。プログラムやファイルを開くのが遅くなります。", zh: "读写 {}。程序和文件打开变慢。", rate(io))
                }
            };
            add(
                About::Disk(d.id.clone()),
                Grade::Note,
                tf!("Диск «{}» занят на {}", "The disk {} is {} busy", de: "Der Datenträger {} ist zu {} ausgelastet", es: "El disco {} está ocupado al {}", fr: "Le disque {} est occupé à {}", pl: "Dysk {} jest zajęty w {}", ja: "ディスク {} の使用率は {} です", zh: "磁盘 {} 忙碌 {}", name, percent(d.active)),
                text,
                by.and_then(|(g, _)| g.most(|p| p.disk.unwrap_or(0.0))),
            );
        }
    }
    if let Some((g, n)) = most(&all, |g| g.net()).filter(|x| x.1 > 1e6) {
        add(
            About::Net,
            Grade::Note,
            tf!("«{}» занимает сеть", "{} keeps the network busy", de: "{} beschäftigt das Netzwerk", es: "{} ocupa la red", fr: "{} occupe le réseau", pl: "{} zajmuje sieć", ja: "{} がネットワークを使っています", zh: "{} 正在占用网络", g.name()),
            tf!("{}, больше всех остальных. Загрузки и видео в других программах идут медленнее.", "{}, more than any other. Downloads and videos elsewhere get slower.", de: "{}, mehr als jedes andere Programm. Downloads und Videos anderswo werden langsamer.", es: "{}, más que ningún otro. Las descargas y los vídeos en otros programas van más lentos.", fr: "{}, plus que tout autre. Les téléchargements et vidéos ailleurs ralentissent.", pl: "{}, więcej niż każdy inny. Pobieranie i wideo w innych programach zwalniają.", ja: "{} で最も多く使っています。ほかのダウンロードや動画が遅くなります。", zh: "{}，超过其他所有程序。其他下载和视频会变慢。", rate(n)),
            g.most(|p| p.net.unwrap_or(0.0)),
        );
    }
    // One or two wait for a moment all the time.
    let stuck: Vec<&Proc> = s.procs.iter().filter(|p| p.state == State::Blocked && p.uid != 0).collect();
    if stuck.len() >= 3 {
        let names: Vec<&str> = stuck.iter().take(4).map(|p| p.app_name.as_deref().unwrap_or(&p.name)).collect();
        add(
            About::Stuck,
            Grade::Note,
            tf!("Ждут диска: {}", "Waiting for a disk: {}", de: "Warten auf einen Datenträger: {}", es: "Esperan un disco: {}", fr: "En attente d’un disque : {}", pl: "Czekają na dysk: {}", ja: "ディスク待ち: {}", zh: "正在等待磁盘：{}", stuck.len()),
            tf!("{}. Пока диск не ответит, они стоят.", "{}. They stand still until the disk answers.", de: "{}. Sie stehen still, bis der Datenträger antwortet.", es: "{}. Están parados hasta que el disco responda.", fr: "{}. Ils sont à l’arrêt jusqu’à ce que le disque réponde.", pl: "{}. Stoją, dopóki dysk nie odpowie.", ja: "{}。ディスクが応答するまで止まります。", zh: "{}。磁盘响应之前它们会停住。", names.join(", ")),
            Some(stuck[0].pid),
        );
    }
    let odd: Vec<(&Proc, String)> = s.procs.iter().filter_map(|p| suspect::reasons(p).into_iter().find(|r| r.weight >= 3).map(|r| (p, r.text))).collect();
    if let Some((p, why)) = odd.first() {
        let names: Vec<&str> = odd.iter().take(5).map(|o| o.0.name.as_str()).collect();
        add(
            About::Odd,
            Grade::Bad,
            tf!("Подозрительные процессы: {}", "Suspicious processes: {}", de: "Verdächtige Prozesse: {}", es: "Procesos sospechosos: {}", fr: "Processus suspects : {}", pl: "Podejrzane procesy: {}", ja: "不審なプロセス: {}", zh: "可疑进程：{}", names.join(", ")),
            format!("{}: {why}", p.name),
            Some(p.pid),
        );
    }
    out.sort_by_key(|h| std::cmp::Reverse(h.grade as u8));
    if out.is_empty() {
        out.push(Hint {
            about: About::Nothing,
            grade: Grade::Good,
            title: t!("Всё в порядке", "All is well", de: "Alles in Ordnung", es: "Todo está bien", fr: "Tout va bien", pl: "Wszystko w porządku", ja: "問題ありません", zh: "一切正常").into(),
            text: t!("Всё в порядке: ни один процесс не потребляет заметно больше обычного.", "All good: no process uses noticeably more than usual.", ar: "كل شيء على ما يرام: لا تستخدم أي عملية أكثر من المعتاد بشكل ملحوظ.", ja: "問題なし: 通常より大幅に多く使用しているプロセスはありません。", pt: "Tudo certo: nenhum processo usa visivelmente mais que o normal.", zh: "一切正常：没有进程的占用明显高于平时。", es: "Todo bien: ningún proceso usa bastante más de lo normal.", de: "Alles in Ordnung: Kein Prozess verbraucht spürbar mehr als üblich.", fr: "Tout va bien : aucun processus n’utilise sensiblement plus de ressources que d’habitude.", tr: "Her şey yolunda: hiçbir işlem normalden belirgin biçimde fazla kaynak kullanmıyor.", tw: "一切正常：沒有任何處理程序的資源佔用明顯高於平時。", uk: "Усе гаразд: жоден процес не споживає помітно більше звичайного.", pl: "Wszystko w porządku: żaden proces nie zużywa zauważalnie więcej niż zwykle.").split_once(": ").map_or(String::new(), |(_, rest)| {
                let mut c = rest.chars();
                c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
            }),
            pid: None,
        });
    }
    out
}

/// Programs that do a good part of their work while nobody looks, and that lose nothing when they are closed: they keep
/// what they have on a server, or ask before they go.
pub const IDLE: [(&str, What); 28] = [
    ("dropbox", What::Sync),
    ("nextcloud", What::Sync),
    ("owncloud", What::Sync),
    ("megasync", What::Sync),
    ("insync", What::Sync),
    ("onedrive", What::Sync),
    ("slack", What::Chat),
    ("discord", What::Chat),
    ("telegram", What::Chat),
    ("signal", What::Chat),
    ("element", What::Chat),
    ("whatsapp", What::Chat),
    ("zapzap", What::Chat),
    ("skype", What::Chat),
    ("teams", What::Chat),
    ("teams-for-linux", What::Chat),
    ("zoom", What::Chat),
    ("mattermost", What::Chat),
    ("steam", What::Games),
    ("lutris", What::Games),
    ("heroic", What::Games),
    ("bottles", What::Games),
    ("itch", What::Games),
    ("epicgames", What::Games),
    ("spotify", What::Music),
    ("rhythmbox", What::Music),
    ("jetbrains-toolbox", What::Updates),
    ("gnome-software", What::Updates),
];
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Sync,
    Chat,
    Games,
    Music,
    Updates,
}
impl What {
    pub fn text(self) -> &'static str {
        match self {
            What::Sync => {
                t!("Не синхронизирует файлы, пока закрыт", "Files are not synced while it is closed", de: "Dateien werden nicht abgeglichen, solange es zu ist", es: "No sincroniza archivos mientras está cerrado", fr: "Les fichiers ne sont pas synchronisés tant qu’il est fermé", pl: "Nie synchronizuje plików, gdy jest zamknięty", ja: "閉じている間はファイルを同期しません", zh: "关闭期间不同步文件")
            }
            What::Chat => {
                t!("Сообщения придут, когда вы его откроете", "Messages come when you open it again", de: "Nachrichten kommen, wenn du es wieder öffnest", es: "Los mensajes llegarán cuando lo abras", fr: "Les messages arriveront à la réouverture", pl: "Wiadomości przyjdą po ponownym otwarciu", ja: "メッセージは次に開いたときに届きます", zh: "再次打开后才会收到消息")
            }
            What::Games => {
                t!("Загрузки игр остановятся", "Downloads of games stop", de: "Downloads von Spielen halten an", es: "Las descargas de juegos se detienen", fr: "Les téléchargements de jeux s’arrêtent", pl: "Pobieranie gier się zatrzyma", ja: "ゲームのダウンロードは止まります", zh: "游戏下载会停止")
            }
            What::Music => {
                t!("Музыка остановится", "The music stops", de: "Die Musik hält an", es: "La música se detiene", fr: "La musique s’arrête", pl: "Muzyka się zatrzyma", ja: "音楽は止まります", zh: "音乐会停止")
            }
            What::Updates => {
                t!("Ищет обновления в фоне", "Looks for updates in the background", de: "Sucht im Hintergrund nach Updates", es: "Busca actualizaciones en segundo plano", fr: "Cherche des mises à jour en arrière-plan", pl: "Szuka aktualizacji w tle", ja: "バックグラウンドで更新を確認します", zh: "在后台检查更新")
            }
        }
    }
}
/// What an app is, by its name or that of its program: `com.slack.Slack`, `slack_slack`, `Telegram`. Whole words only, so
/// that `steam` is not found in `Steamed Rice`.
fn what(name: &str, list: &[(&str, What)]) -> Option<What> {
    let name = name.to_lowercase();
    let words: Vec<&str> = name.split(['.', '_', ' ', '/']).collect();
    list.iter().find(|(n, _)| words.iter().any(|w| w == n || w.strip_suffix("desktop") == Some(n) || w.strip_suffix("-desktop") == Some(n))).map(|i| i.1)
}
#[derive(Clone, Debug, PartialEq)]
pub struct Closable {
    pub app: String,
    pub name: String,
    pub icon: Option<String>,
    pub what: What,
    pub cpu: f32,
    pub mem: u64,
    /// The ones to ask, with the moment they started: the first of each tree, which ends the others itself.
    pub pids: Vec<(u32, i64)>,
}
/// Apps of this user that can be closed and opened again, the largest first. Only those with an id: without it nobody
/// could open them again.
pub fn closable(s: &Snapshot, uid: u32, list: &[(&str, What)]) -> Vec<Closable> {
    let mut out: Vec<Closable> = groups(s)
        .into_iter()
        .filter(|g| g.all.iter().all(|p| p.uid == uid && !p.vital && p.app.is_some()))
        .filter_map(|g| {
            let what = what(g.key, list)?;
            let inside = |pid: u32| g.all.iter().any(|p| p.pid == pid && !around(&p.name));
            let pids = g.all.iter().filter(|p| !inside(p.ppid) && !around(&p.name)).map(|p| (p.pid, p.started)).collect();
            Some(Closable { app: g.key.into(), name: g.name().into(), icon: g.all.iter().find_map(|p| p.icon.clone()), what, cpu: g.cpu(), mem: g.mem(), pids })
        })
        .collect();
    out.sort_by(|a, b| b.mem.cmp(&a.mem).then_with(|| a.app.cmp(&b.app)));
    out
}

/// How many readings a hint stays after its cause has gone. What is true every other second would flicker otherwise.
const STAY: u64 = 4;
/// Takes the hints of a reading into those that are shown.
pub fn steady(shown: &mut Vec<(Hint, u64)>, new: Vec<Hint>, number: u64) {
    shown.retain(|(h, at)| h.about != About::Nothing && number.wrapping_sub(*at) < STAY);
    for h in new {
        match shown.iter_mut().find(|s| s.0.about == h.about) {
            Some(s) => *s = (h, number),
            None => shown.push((h, number)),
        }
    }
    if shown.len() > 1 {
        shown.retain(|s| s.0.about != About::Nothing);
    }
    shown.sort_by_key(|s| std::cmp::Reverse(s.0.grade as u8));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::Disk;

    const G: u64 = 1 << 30;
    fn proc(pid: u32, name: &str, app: Option<&str>) -> Proc {
        Proc { pid, name: name.into(), app: app.map(Into::into), uid: 1000, started: 100 + i64::from(pid), ..Default::default() }
    }
    fn calm() -> Snapshot {
        let mut s = Snapshot { procs: vec![proc(10, "bash", None)], ..Default::default() };
        (s.mem.total, s.mem.used) = (32 * G, 8 * G);
        s
    }
    fn about(s: &Snapshot, saver: bool) -> Vec<About> {
        hints(s, saver).into_iter().map(|h| h.about).collect()
    }

    #[test]
    fn a_calm_computer_has_one_good_line() {
        let h = hints(&calm(), true);
        assert_eq!((h.len(), h[0].grade, h[0].title.as_str()), (1, Grade::Good, "All is well"));
        assert_eq!(h[0].text, "No process uses noticeably more than usual.");
    }
    #[test]
    fn processes_of_one_app_count_together() {
        let mut s = calm();
        for i in 0..4 {
            s.procs.push(Proc { avg: 3.0 + i as f32, cpu: 2.0, app_name: Some("Firefox".into()), ..proc(20 + i, "web", Some("org.mozilla.firefox")) });
        }
        s.procs.push(Proc { avg: 7.9, ..proc(50, "make", None) });
        let h = hints(&s, false);
        assert_eq!(h.len(), 1);
        assert_eq!((h[0].title.as_str(), h[0].pid), ("Firefox keeps the processor busy", Some(23)), "the busiest of them is the one to look at");
        assert_eq!(h[0].text, "18% on average over the last 30 s, 8% now. All others get less of it.");
    }
    #[test]
    fn the_worst_comes_first() {
        let mut s = calm();
        s.procs.push(Proc { avg: 12.0, cpu: 9.0, net: Some(5e6), ..proc(20, "curl", None) });
        s.procs.push(Proc { avg: 20.0, cpu: 0.4, ..proc(21, "tar", None) });
        s.cpu.load = 95.0;
        s.cpu.temp = Some(97.0);
        assert_eq!(about(&s, true), [About::Full, About::Hot, About::Load("curl".into()), About::Saver, About::Net]);
        // Of devices: a little is there all the time.
        s = calm();
        s.cpu.irq = 2.0;
        assert_eq!(about(&s, false), [About::Nothing]);
        s.cpu.irq = 7.4;
        assert_eq!(hints(&s, false)[0].title, "Drivers take 7% of the processor");
    }
    #[test]
    fn memory_says_who_has_it() {
        let mut s = calm();
        s.mem.used = 28 * G;
        s.procs = (1..=4).map(|i| Proc { mem: u64::from(i) * G, ..proc(i, &format!("p{i}"), None) }).collect();
        let h = hints(&s, false);
        assert_eq!((h[0].title.as_str(), h[0].pid), ("Memory is 88% full", Some(4)));
        assert_eq!(h[0].text, "The most is with p4 (4.00 GB), p3 (3.00 GB), p2 (2.00 GB). Close what you do not need.");
        // Swap in use while there is memory left is what was put away long ago.
        let mut s = calm();
        (s.mem.swap_total, s.mem.swap_used) = (8 * G, 6 * G);
        assert_eq!(about(&s, false), [About::Nothing]);
        s.mem.used = 24 * G;
        assert_eq!(about(&s, false), [About::Swap]);
    }
    #[test]
    fn a_disk_is_either_slow_or_busy() {
        let mut s = calm();
        s.disks = vec![
            Disk { id: "sda".into(), active: 99.0, response: 120.0, ..Default::default() },
            Disk { id: "sdb".into(), active: 97.0, response: 3.0, ..Default::default() },
            Disk { id: "sdc".into(), active: 30.0, response: 300.0, ..Default::default() },
        ];
        assert_eq!(about(&s, false), [About::Slow("sda".into()), About::Disk("sdb".into())]);
    }
    #[test]
    fn hints_do_not_flicker() {
        let hint = |about, grade| Hint { about, grade, title: String::new(), text: String::new(), pid: None };
        let good = || vec![hint(About::Nothing, Grade::Good)];
        let mut shown = vec![];
        steady(&mut shown, good(), 1);
        assert_eq!(shown[0].0.about, About::Nothing);
        steady(&mut shown, vec![hint(About::Net, Grade::Note)], 2);
        steady(&mut shown, vec![hint(About::Full, Grade::Bad)], 3);
        assert_eq!(shown.iter().map(|s| &s.0.about).collect::<Vec<_>>(), [&About::Full, &About::Net]);
        (4..6).for_each(|n| steady(&mut shown, good(), n));
        assert_eq!(shown.len(), 2, "not gone yet, and no `All is well` next to them");
        (6..8).for_each(|n| steady(&mut shown, good(), n));
        assert_eq!(shown.iter().map(|s| &s.0.about).collect::<Vec<_>>(), [&About::Nothing]);
        steady(&mut shown, vec![hint(About::Net, Grade::Note)], 90);
        steady(&mut shown, good(), 1);
        assert_eq!(shown.len(), 1, "the readings began anew");
    }
    #[test]
    fn only_known_apps_of_this_user_can_be_closed() {
        for (name, what) in [
            ("com.slack.Slack", Some(What::Chat)),
            ("slack_slack", Some(What::Chat)),
            ("org.telegram.desktop", Some(What::Chat)),
            ("org.signal.Signal", Some(What::Chat)),
            ("com.valvesoftware.Steam", Some(What::Games)),
            ("dropbox", Some(What::Sync)),
            ("Steamed Rice", None),
            ("org.gnome.TextEditor", None),
            ("firefox", None),
        ] {
            assert_eq!(super::what(name, &IDLE), what, "{name}");
        }
        let mut s = calm();
        s.procs = vec![
            proc(20, "slack", Some("com.slack.Slack")),
            Proc { ppid: 20, mem: G, ..proc(21, "slack", Some("com.slack.Slack")) },
            Proc { uid: 0, ..proc(30, "dropbox", Some("dropbox")) },
            proc(40, "steam", None),
            Proc { vital: true, ..proc(50, "spotify", Some("spotify")) },
        ];
        let c = closable(&s, 1000, &IDLE);
        assert_eq!(c.len(), 1);
        assert_eq!((c[0].app.as_str(), c[0].mem, c[0].pids.as_slice()), ("com.slack.Slack", G, &[(20, 120)][..]), "the first of the tree is asked");
    }
}
