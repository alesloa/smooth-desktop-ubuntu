//! What is done to the rows that are chosen.
use super::*;
use crate::data::{Proc, State};
use crate::store::Rule;
use crate::sys::process::{self, Signal};
use crate::sys::services::{Do, Service};
use crate::sys::startup::Item;
use crate::sys::users::Session;
use smooth_kit::dialog::{self, ask, Kind};
use smooth_kit::gtk::gio;
use std::path::{Path, PathBuf};

/// The rank of the efficiency mode: what nobody else wants of the processor.
const EFFICIENT: i32 = 19;
/// What a rule gives to a program that takes too much: below normal.
const LOWER: i32 = 5;
/// How long something may take to end before we ask whether to end it by force.
const PATIENCE: Duration = Duration::from_millis(3000);

pub(super) fn cancel() -> &'static str {
    t!("Отмена", "Cancel", de: "Abbrechen", es: "Cancelar", fr: "Annuler", pl: "Anuluj", pt: "Cancelar", it: "Annulla", uk: "Скасувати", ja: "キャンセル", zh: "取消")
}
fn as_admin() -> &'static str {
    t!("Как администратор", "As administrator", de: "Als Administrator", es: "Como administrador", fr: "En tant qu’administrateur", pl: "Jako administrator", pt: "Como administrador", it: "Come amministratore", uk: "Як адміністратор", ja: "管理者として", zh: "以管理员身份")
}
fn needs_admin() -> &'static str {
    t!("Нужны права администратора", "This needs the rights of an administrator", de: "Dafür sind Administratorrechte nötig", es: "Se necesitan permisos de administrador", fr: "Il faut les droits d’administrateur", pl: "Potrzebne są uprawnienia administratora", pt: "São necessários direitos de administrador", it: "Servono i diritti di amministratore", uk: "Потрібні права адміністратора", ja: "管理者権限が必要です", zh: "需要管理员权限")
}
/// A question that somebody has just asked for, so Enter says yes to it. `ask` leaves the keyboard on the first button, which is `Cancel`.
async fn sure(parent: &gtk::ApplicationWindow, title: &str, text: &str, buttons: &[(&str, Kind)]) -> Option<usize> {
    let (win, body) = dialog::window(parent, title, 420);
    if !text.is_empty() {
        let l = gtk::Label::builder().label(text).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).max_width_chars(56).build();
        l.add_css_class("dim");
        body.append(&l);
    }
    ask::enter_is_yes(&win);
    dialog::answer(&win, &body, buttons).await
}
/// The names, and how many more there are.
fn names(procs: &[Proc]) -> String {
    let mut all: Vec<&str> = procs.iter().map(|p| p.name.as_str()).collect();
    all.sort();
    all.dedup();
    let more = all.len().saturating_sub(4);
    all.truncate(4);
    all.join(", ") + &if more > 0 { format!(" +{more}") } else { String::new() }
}

impl App {
    pub(super) fn chosen_services(&self) -> Vec<Service> {
        let keys: HashSet<String> = self.table.chosen().into_iter().map(|r| r.key).collect();
        self.data.borrow().services.iter().flatten().filter(|s| keys.contains(&model::service_key(s))).cloned().collect()
    }
    pub(super) fn chosen_startup(&self) -> Vec<Item> {
        let keys: HashSet<String> = self.table.chosen().into_iter().map(|r| r.key).collect();
        self.data.borrow().startup.iter().flatten().filter(|i| keys.contains(&i.id)).cloned().collect()
    }
    /// Their numbers.
    pub(super) fn chosen_rules(&self) -> Vec<usize> {
        self.table.chosen().iter().filter_map(|r| r.key.parse().ok()).collect()
    }
    pub(super) fn chosen_session(&self) -> Option<Session> {
        let rows = self.table.chosen();
        let user = rows.first()?.key.strip_prefix("user:")?;
        let d = self.data.borrow();
        let mut of = d.sessions.iter().filter(|s| s.user == user);
        of.clone().find(|s| s.active).or_else(|| of.next()).cloned()
    }
    /// The row of the service that the chosen processes belong to.
    pub(super) fn chosen_service_key(&self) -> Option<String> {
        let procs = self.chosen_procs();
        let unit = menus::shared(&procs, |p| p.unit.clone()).filter(|u| u.ends_with(".service"))?;
        let d = self.data.borrow();
        let of: Vec<&Service> = d.services.iter().flatten().filter(|s| s.id == unit).collect();
        // The system and the user can both have one of that name.
        of.iter().find(|s| procs.iter().any(|p| p.pid == s.pid)).or(of.first()).map(|s| model::service_key(s))
    }
    /// Rules go by the name of the program, so there has to be one.
    pub(super) fn rule_name(&self, procs: &[Proc]) -> Option<String> {
        menus::shared(procs, |p| Some(p.name.to_lowercase())).filter(|n| !n.is_empty())
    }

    pub(super) fn act_rows(&self, act: Act) {
        match act {
            Act::ServiceDo(what) => self.act_services(what),
            Act::Startup(on) => self.each_startup(move |i| sys::startup::set(i, on), if on { t!("включено", "enabled", ar: "مفعّل", ja: "有効", pt: "ativado", zh: "已启用", es: "habilitado", de: "aktiviert", fr: "activé", tr: "etkin", tw: "已啟用", uk: "увімкнено", pl: "włączone") } else { t!("отключено", "disabled", ar: "معطّل", ja: "無効", pt: "desativado", zh: "已禁用", es: "deshabilitado", de: "deaktiviert", fr: "désactivé", tr: "devre dışı", tw: "已停用", uk: "вимкнено", pl: "wyłączone") }),
            Act::StartupRemove => self.remove_startup(),
            Act::Log => self.chosen_services().into_iter().next().into_iter().for_each(|s| self.show_log(s)),
            Act::RuleEdit | Act::RuleToggle | Act::RuleDelete => self.act_rules(act),
            Act::Lock | Act::SignOut => self.act_session(act == Act::SignOut),
            Act::Service => {
                if let Some(k) = self.chosen_service_key() {
                    *self.wanted.borrow_mut() = Some((k, Instant::now()));
                    self.show_page(Page::Services);
                }
            }
            Act::Details => {
                if let Some(pid) = self.table.chosen().iter().find_map(|r| r.pids.first().copied()) {
                    self.go_details(pid);
                }
            }
            Act::Web => {
                let rows = self.table.chosen();
                let name = self.chosen_procs().first().map(|p| p.name.clone()).unwrap_or_else(|| rows[0].cells[0].clone());
                let url = smooth_kit::theme::config().search.engine.url(&name);
                gtk::UriLauncher::new(&url).launch(Some(&self.w.win), gio::Cancellable::NONE, |_| {});
            }
            Act::Folder => {
                let path = match self.page.get() {
                    Page::Startup => self.chosen_startup().into_iter().next().map(|i| i.file),
                    _ => self.chosen_procs().into_iter().find_map(|p| p.exe),
                };
                match path {
                    Some(p) => self.reveal(p),
                    None => self.toast(t!("Путь к файлу недоступен (системный или защищённый процесс)", "File path unavailable (system or protected process)", ar: "مسار الملف غير متاح (عملية نظام أو محمية)", ja: "ファイルのパスを取得できません (システムまたは保護されたプロセス)", pt: "Caminho do arquivo indisponível (processo do sistema ou protegido)", zh: "无法获取文件路径（系统进程或受保护进程）", es: "Ruta del archivo no disponible (proceso del sistema o protegido)", de: "Dateipfad nicht verfügbar (System- oder geschützter Prozess)", fr: "Chemin du fichier indisponible (processus système ou protégé)", tr: "Dosya yolu yok (sistem veya korumalı işlem)", tw: "無法取得檔案路徑（系統或受保護的處理程序）", uk: "Шлях до файлу недоступний (системний або захищений процес)", pl: "Ścieżka pliku niedostępna (proces systemowy lub chroniony)")),
                }
            }
            _ => self.act_procs(act),
        }
    }

    fn act_procs(&self, act: Act) {
        let procs = self.chosen_procs();
        let Some(first) = procs.first().cloned() else { return };
        match act {
            Act::End => self.end(procs, Signal::End, false),
            Act::EndNow => self.end(procs, Signal::Kill, false),
            Act::EndTree => {
                let roots: Vec<u32> = procs.iter().map(|p| p.pid).collect();
                let all: HashSet<u32> = model::tree(&self.data.borrow().snap.procs, &roots).into_iter().collect();
                let all = self.data.borrow().snap.procs.iter().filter(|p| all.contains(&p.pid)).cloned().collect();
                self.end(all, Signal::End, true)
            }
            Act::Stop(on) => {
                let sig = if on { Signal::Stop } else { Signal::Go };
                let procs: Vec<Proc> = procs.into_iter().filter(|p| (p.state == State::Stopped) != on).collect();
                let a = self.rc();
                task::spawn(async move {
                    if on && !a.sure_of_vital(&procs).await {
                        return;
                    }
                    a.each(if on { t!("Приостановка", "Suspending", ar: "جارٍ التعليق", ja: "中断中", pt: "Suspendendo", zh: "正在挂起", es: "Suspendiendo", de: "Anhalten", fr: "Suspension en cours", tr: "Askıya alınıyor", tw: "正在暫停", uk: "Призупинення", pl: "Wstrzymywanie") } else { t!("Возобновление", "Resuming", ar: "جارٍ الاستئناف", ja: "再開中", pt: "Retomando", zh: "正在继续", es: "Reanudando", de: "Fortsetzen", fr: "Reprise en cours", tr: "Devam ettiriliyor", tw: "正在繼續", uk: "Продовження", pl: "Wznawianie") }, procs, move |p, admin| process::signal(p.pid, p.started, sig, admin)).await;
                });
            }
            Act::Efficiency => {
                let on = !procs.iter().all(|p| p.nice >= model::LOW);
                self.rank(if on { t!("Режим эффективности включён", "Efficiency mode on", ar: "وضع الكفاءة يعمل", ja: "効率モードをオンにしました", pt: "Modo de eficiência ligado", zh: "能效模式已开启", es: "Modo de eficiencia activado", de: "Effizienzmodus an", fr: "Mode d’efficacité activé", tr: "Verimlilik modu açık", tw: "已開啟效率模式", uk: "Режим ефективності увімкнено", pl: "Tryb wydajności włączony") } else { t!("Режим эффективности выключен", "Efficiency mode off", ar: "وضع الكفاءة متوقف", ja: "効率モードをオフにしました", pt: "Modo de eficiência desligado", zh: "能效模式已关闭", es: "Modo de eficiencia desactivado", de: "Effizienzmodus aus", fr: "Mode d’efficacité désactivé", tr: "Verimlilik modu kapalı", tw: "已關閉效率模式", uk: "Режим ефективності вимкнено", pl: "Tryb wydajności wyłączony") }, procs, if on { EFFICIENT } else { 0 });
            }
            Act::Rank(nice) => self.rank(t!("Приоритет", "Priority", ar: "الأولوية", ja: "優先度", pt: "Prioridade", zh: "优先级", es: "Prioridad", de: "Priorität", fr: "Priorité", tr: "Öncelik", tw: "優先順序", uk: "Пріоритет", pl: "Priorytet"), procs, nice),
            Act::Cores(Some(cores)) => {
                let a = self.rc();
                task::spawn(async move {
                    a.each(t!("Привязка к ядрам", "Core affinity", ar: "تقارب الأنوية", ja: "コア アフィニティ", pt: "Afinidade de núcleos", zh: "CPU 相关性", es: "Afinidad de núcleos", de: "Kernaffinität", fr: "Affinité des cœurs", tr: "Çekirdek ataması", tw: "核心親和性", uk: "Прив'язка до ядер", pl: "Koligacja rdzeni"), procs, move |p, _| process::set_cores(p.pid, p.started, &cores)).await;
                });
            }
            Act::Cores(None) => self.ask_cores(procs),
            Act::CopyCommand => {
                let all: Vec<&str> = procs.iter().map(|p| p.cmd.as_str()).filter(|c| !c.is_empty()).collect();
                if all.is_empty() {
                    return self.toast(t!("Командная строка недоступна для этого процесса", "Command line unavailable for this process", ar: "سطر الأوامر غير متاح لهذه العملية", ja: "このプロセスのコマンド ラインを取得できません", pt: "Linha de comando indisponível para este processo", zh: "此进程无法获取命令行", es: "Línea de comandos no disponible para este proceso", de: "Befehlszeile für diesen Prozess nicht verfügbar", fr: "Ligne de commande indisponible pour ce processus", tr: "Bu işlemin komut satırı alınamıyor", tw: "無法取得此處理程序的命令列", uk: "Командний рядок недоступний для цього процесу", pl: "Wiersz polecenia niedostępny dla tego procesu"));
                }
                self.copy(&all.join("\n"), t!("Командная строка скопирована", "Command line copied", ar: "نُسخ سطر الأوامر", ja: "コマンド ラインをコピーしました", pt: "Linha de comando copiada", zh: "已复制命令行", es: "Línea de comandos copiada", de: "Befehlszeile kopiert", fr: "Ligne de commande copiée", tr: "Komut satırı kopyalandı", tw: "已複製命令列", uk: "Командний рядок скопійовано", pl: "Skopiowano wiersz polecenia"));
            }
            Act::Properties => self.show_properties(&first),
            Act::RuleRank(nice) => {
                let Some(name) = self.rule_name(&procs) else { return };
                let mut all = store::rules();
                match all.iter_mut().find(|r| r.program == name && r.above <= 0.0 && !r.end) {
                    Some(r) => (r.nice, r.enabled) = (Some(nice), true),
                    None => all.push(Rule { program: name.clone(), enabled: true, nice: Some(nice), ..Default::default() }),
                }
                self.put_rules(all);
                self.toast(&format!("{}: {} ({name})", t!("Всегда использовать приоритет", "Always use priority", ar: "استخدام الأولوية دائمًا", ja: "常に使用する優先度", pt: "Sempre usar prioridade", zh: "始终使用优先级", es: "Usar siempre la prioridad", de: "Priorität immer verwenden", fr: "Toujours utiliser la priorité", tr: "Her zaman bu önceliği kullan", tw: "一律使用優先順序", ko: "항상 우선순위 사용", uk: "Завжди використовувати пріоритет", pl: "Zawsze używaj priorytetu"), process::rank(nice)));
            }
            Act::RuleLower | Act::RuleNotify => {
                let Some(name) = self.rule_name(&procs) else { return };
                let new = Rule { program: name.clone(), enabled: true, above: 25.0, secs: 60, nice: (act == Act::RuleLower).then_some(LOWER), ..Default::default() };
                let mut all = store::rules();
                if all.iter().any(|r| Rule { enabled: true, hits: 0, ..r.clone() } == new) {
                    return self.toast(t!("Такое правило уже есть (страница «Правила»)", "This rule already exists ('Rules' page)", ar: "هذه القاعدة موجودة بالفعل (صفحة 'القواعد')", ja: "このルールはすでに存在します (「ルール」ページ)", pt: "Esta regra já existe (página 'Regras')", zh: "该规则已存在（「规则」页面）", es: "Esta regla ya existe (página «Reglas»)", de: "Diese Regel gibt es bereits (Seite „Regeln“)", fr: "Cette règle existe déjà (page « Règles »)", tr: "Bu kural zaten var ('Kurallar' sayfası)", tw: "此規則已存在（「規則」頁面）", uk: "Таке правило вже існує (сторінка «Правила»)", pl: "Taka reguła już istnieje (strona „Reguły”)"));
                }
                all.push(new);
                self.put_rules(all);
                self.toast(&tf!("Правило добавлено: «{name}» — ЦП > 25% дольше 60 с", "Rule added: '{name}' - CPU > 25% for over 60 s", ar: "أُضيفت القاعدة: '{name}' - CPU > 25% لأكثر من 60 s", ja: "ルールを追加しました: '{name}' - CPU が 60 秒を超えて 25% 超", pt: "Regra adicionada: '{name}' - CPU > 25% por mais de 60 s", zh: "已添加规则：「{name}」——CPU 超过 25% 持续 60 秒以上", es: "Regla añadida: «{name}»: CPU > 25% durante más de 60 s", de: "Regel hinzugefügt: „{name}“ - CPU > 25 % länger als 60 s", fr: "Règle ajoutée : « {name} » — processeur > 25 % pendant plus de 60 s", tr: "Kural eklendi: '{name}' - CPU 60 saniyeden uzun süre %25'i aştı", tw: "已新增規則：「{name}」——CPU > 25% 持續超過 60 秒", uk: "Правило додано: «{name}» — ЦП > 25% довше 60 с", pl: "Dodano regułę: „{name}” – CPU > 25% przez ponad 60 s"));
            }
            _ => {}
        }
    }
    fn rank(&self, what: &'static str, procs: Vec<Proc>, nice: i32) {
        let a = self.rc();
        task::spawn(async move {
            a.each(what, procs, move |p, admin| process::set_nice(p.pid, p.started, nice, admin)).await;
        });
    }

    /// Asks where something can be lost, and comes back to what is still there after a while.
    fn end(&self, procs: Vec<Proc>, sig: Signal, tree: bool) {
        let a = self.rc();
        task::spawn(async move {
            if !a.sure_of_vital(&procs).await {
                return;
            }
            let many = procs.len() > 1 && !procs.iter().any(|p| p.vital);
            if many && a.settings.borrow().ask_before_end {
                let text = tf!("Завершить процессов: {} (для дерева — вместе с потомками)?", "End {} processes (for a tree, together with their children)?", ar: "إنهاء {} عملية (للشجرة، مع عملياتها الفرعية)؟", ja: "{} 個のプロセスを終了しますか (ツリーの場合は子プロセスも含む)?", pt: "Finalizar {} processos (no caso de árvore, junto com os filhos)?", zh: "结束 {} 个进程（若是进程树，将连同子进程一起结束）？", es: "¿Finalizar {} procesos (en un árbol, junto con sus procesos hijos)?", de: "{} Prozesse beenden (bei einer Struktur zusammen mit ihren untergeordneten Prozessen)?", fr: "Terminer {} processus (avec leurs enfants pour une arborescence) ?", tr: "{} işlem sonlandırılsın mı (ağaçsa alt işlemleriyle birlikte)?", tw: "確定要結束 {} 個處理程序（若為樹狀目錄，將連同子處理程序一併結束）？", uk: "Завершити процесів: {} (для дерева — разом із дочірніми)?", pl: "Zakończyć procesy ({}) (w przypadku drzewa razem z procesami podrzędnymi)?", procs.len());
                let title = if tree {
                    t!("Завершить дерево процессов", "End process tree", ar: "إنهاء شجرة العمليات", ja: "プロセス ツリーの終了", pt: "Finalizar árvore de processos", zh: "结束进程树", es: "Finalizar árbol de procesos", de: "Prozessstruktur beenden", fr: "Terminer l’arborescence des processus", tr: "İşlem ağacını sonlandır", tw: "結束處理程序樹狀目錄", uk: "Завершити дерево процесів", pl: "Zakończ drzewo procesów")
                } else {
                    t!("Снять задачу", "End task", ar: "إنهاء المهمة", ja: "タスクの終了", pt: "Finalizar tarefa", zh: "结束任务", es: "Finalizar tarea", de: "Task beenden", fr: "Terminer la tâche", tr: "Görevi sonlandır", tw: "結束工作", uk: "Зняти завдання", pl: "Zakończ zadanie")
                };
                if sure(&a.w.win, title, &format!("{text}\n{}", names(&procs)), &[(cancel(), Kind::Plain), (t!("Снять задачу", "End task", ar: "إنهاء المهمة", ja: "タスクの終了", pt: "Finalizar tarefa", zh: "结束任务", es: "Finalizar tarea", de: "Task beenden", fr: "Terminer la tâche", tr: "Görevi sonlandır", tw: "結束工作", uk: "Зняти завдання", pl: "Zakończ zadanie"), Kind::Danger)]).await != Some(1) {
                    return;
                }
            }
            let asked = a.each(t!("Завершение", "Ending", ja: "終了中", pt: "Finalizando", zh: "正在结束", es: "Finalizando", de: "Beenden", fr: "Arrêt en cours", tr: "Sonlandırılıyor", tw: "正在結束", uk: "Завершення", ar: "جارٍ الإنهاء", pl: "Kończenie"), procs, move |p, admin| process::signal(p.pid, p.started, sig, admin)).await;
            if sig == Signal::Kill || asked.is_empty() {
                return;
            }
            glib::timeout_future(PATIENCE).await;
            a.meter.borrow().iter().for_each(|m| m.now());
            glib::timeout_future(Duration::from_millis(600)).await;
            let left: Vec<Proc> = {
                let d = a.data.borrow();
                let now: HashMap<u32, &Proc> = d.snap.procs.iter().map(|p| (p.pid, p)).collect();
                asked.into_iter().filter(|p| now.get(&p.pid).is_some_and(|q| q.started == p.started && q.state != State::Zombie)).collect()
            };
            if left.is_empty() || a.hidden() {
                return;
            }
            let title = tf!("Не завершилось: {}", "Still running: {}", de: "Läuft noch: {}", es: "Sigue en marcha: {}", fr: "Toujours en cours : {}", pl: "Nadal działa: {}", pt: "Ainda em execução: {}", it: "Ancora in esecuzione: {}", uk: "Ще працює: {}", ja: "まだ実行中: {}", zh: "仍在运行：{}", names(&left));
            let text = t!("Завершить принудительно? Несохранённое будет потеряно.", "End it by force? What is not saved is lost.", de: "Sofort beenden? Nicht Gespeichertes geht verloren.", es: "¿Forzar el cierre? Lo que no se haya guardado se perderá.", fr: "Forcer l’arrêt ? Ce qui n’est pas enregistré sera perdu.", pl: "Wymusić zakończenie? Niezapisane dane przepadną.", pt: "Forçar o encerramento? O que não foi salvo será perdido.", it: "Forzare la chiusura? Ciò che non è salvato andrà perso.", uk: "Завершити примусово? Незбережене буде втрачено.", ja: "強制終了しますか？保存していない内容は失われます。", zh: "强制结束？未保存的内容将丢失。");
            let force = t!("Завершить принудительно", "End by force", de: "Sofort beenden", es: "Forzar cierre", fr: "Forcer l’arrêt", pl: "Wymuś zakończenie", pt: "Forçar encerramento", it: "Termina subito", uk: "Завершити примусово", ja: "強制終了", zh: "强制结束");
            if sure(
                &a.w.win,
                &title,
                text,
                &[
                    (t!("Подождать", "Wait", de: "Warten", es: "Esperar", fr: "Attendre", pl: "Czekaj", pt: "Esperar", it: "Attendi", uk: "Зачекати", ja: "待つ", zh: "等待"), Kind::Plain),
                    (force, Kind::Danger),
                ],
            )
            .await
                == Some(1)
            {
                a.each(t!("Завершение", "Ending", ja: "終了中", pt: "Finalizando", zh: "正在结束", es: "Finalizando", de: "Beenden", fr: "Arrêt en cours", tr: "Sonlandırılıyor", tw: "正在結束", uk: "Завершення", ar: "جارٍ الإنهاء", pl: "Kończenie"), left, |p, admin| process::signal(p.pid, p.started, Signal::Kill, admin)).await;
            }
        });
    }
    /// The desktop or the system itself: one question, whatever the settings say.
    async fn sure_of_vital(&self, procs: &[Proc]) -> bool {
        let vital: Vec<Proc> = procs.iter().filter(|p| p.vital).cloned().collect();
        if vital.is_empty() {
            return true;
        }
        let title = tf!("Часть системы: {}", "Part of the system: {}", de: "Teil des Systems: {}", es: "Parte del sistema: {}", fr: "Fait partie du système : {}", pl: "Część systemu: {}", pt: "Parte do sistema: {}", it: "Parte del sistema: {}", uk: "Частина системи: {}", ja: "システムの一部: {}", zh: "系统的一部分：{}", names(&vital));
        let text = t!("Без этого сеанс может закрыться, а компьютер — перестать отвечать. Несохранённое будет потеряно.", "Without it your session can close or the computer can stop to answer. What is not saved is lost.", de: "Ohne das kann die Sitzung enden oder der Computer nicht mehr reagieren. Nicht Gespeichertes geht verloren.", es: "Sin esto, la sesión puede cerrarse o el equipo dejar de responder. Lo no guardado se perderá.", fr: "Sans cela, la session peut se fermer ou l’ordinateur ne plus répondre. Ce qui n’est pas enregistré sera perdu.", pl: "Bez tego sesja może się zamknąć, a komputer przestać odpowiadać. Niezapisane dane przepadną.", pt: "Sem isto, a sessão pode fechar ou o computador parar de responder. O que não foi salvo será perdido.", it: "Senza, la sessione può chiudersi o il computer bloccarsi. Ciò che non è salvato andrà perso.", uk: "Без цього сеанс може закритися, а комп’ютер — перестати відповідати. Незбережене буде втрачено.", ja: "これがないとセッションが終了したり、応答しなくなることがあります。保存していない内容は失われます。", zh: "没有它，会话可能关闭，计算机可能停止响应。未保存的内容将丢失。");
        let go = t!("Всё равно", "Do it anyway", de: "Trotzdem", es: "Hacerlo igual", fr: "Continuer quand même", pl: "Mimo to", pt: "Fazer mesmo assim", it: "Fallo comunque", uk: "Усе одно", ja: "それでも実行", zh: "仍然执行");
        ask(&self.w.win, &title, text, &[(cancel(), Kind::Plain), (go, Kind::Danger)]).await == Some(1)
    }
    /// Does it to each and says how it went. Those that were refused can be tried again as administrator.
    /// Gives back where it worked.
    async fn each(&self, what: &'static str, procs: Vec<Proc>, f: impl Fn(&Proc, bool) -> sys::Result<()> + Clone + Send + 'static) -> Vec<Proc> {
        let n = procs.len();
        let run = |procs: Vec<Proc>, admin: bool| {
            let f = f.clone();
            task::background(move || {
                let (mut done, mut denied, mut wrong) = (vec![], vec![], None);
                for p in procs {
                    match f(&p, admin) {
                        Ok(()) => done.push(p),
                        // The password was not given: not one question for each that is left.
                        Err(e) if admin => {
                            wrong = Some(e.text);
                            break;
                        }
                        Err(e) if e.denied => denied.push(p),
                        Err(e) => wrong = Some(e.text),
                    }
                }
                (done, denied, wrong)
            })
        };
        let Ok((mut done, denied, mut wrong)) = run(procs, false).await else { return vec![] };
        if !denied.is_empty() && sure(&self.w.win, needs_admin(), &format!("{what}: {}", names(&denied)), &[(cancel(), Kind::Plain), (as_admin(), Kind::Primary)]).await == Some(1) {
            if let Ok((more, _, e)) = run(denied, true).await {
                done.extend(more);
                wrong = e.or(wrong);
            }
        }
        let ok = done.len();
        self.toast(&match wrong.filter(|w| !w.is_empty()) {
            Some(w) => format!("{what}: {w}"),
            None if ok == n => tf!("{what}: готово ({ok})", "{what}: done ({ok})", ar: "{what}: تم ({ok})", ja: "{what}: 完了 ({ok})", pt: "{what}: concluído ({ok})", zh: "{what}：完成（{ok}）", es: "{what}: listo ({ok})", de: "{what}: erledigt ({ok})", fr: "{what} : terminé ({ok})", tr: "{what}: tamamlandı ({ok})", tw: "{what}：已完成（{ok}）", uk: "{what}: готово ({ok})", pl: "{what}: gotowe ({ok})"),
            None => format!("{what}: {ok} / {n}"),
        });
        self.meter.borrow().iter().for_each(|m| m.now());
        done
    }

    fn act_services(&self, what: Do) {
        let all = self.chosen_services();
        let vital = if matches!(what, Do::Stop | Do::Restart) { model::held_up_by(&self.data.borrow().snap.procs, &all) } else { vec![] };
        let a = self.rc();
        task::spawn(async move {
            if !a.sure_of_vital(&vital).await {
                return;
            }
            let done = task::background(move || all.into_iter().map(|s| (sys::services::act(&s, what), s.id)).collect::<Vec<_>>()).await;
            for (r, n) in done.unwrap_or_default() {
                a.toast(&match r {
                    Ok(()) => tf!("Служба {n}: команда отправлена", "Service {n}: command sent", ar: "الخدمة {n}: أُرسل الأمر", ja: "サービス {n}: コマンドを送信しました", pt: "Serviço {n}: comando enviado", zh: "服务 {n}：命令已发送", es: "Servicio {n}: orden enviada", de: "Dienst {n}: Befehl gesendet", fr: "Service {n} : commande envoyée", tr: "Hizmet {n}: komut gönderildi", tw: "服務 {n}：已傳送命令", uk: "Служба {n}: команду надіслано", pl: "Usługa {n}: wysłano polecenie"),
                    Err(e) => format!("{n}: {}", e.text),
                });
            }
            a.read_soon();
        });
    }
    fn each_startup(&self, f: impl Fn(&Item) -> sys::Result<()> + Send + 'static, done: &'static str) {
        let all = self.chosen_startup();
        let a = self.rc();
        task::spawn(async move {
            let r = task::background(move || all.into_iter().map(|i| (f(&i), i.name)).collect::<Vec<_>>()).await;
            for (r, n) in r.unwrap_or_default() {
                a.toast(&format!("{n}: {}", r.err().map_or(done.into(), |e| e.text)));
            }
            a.read_soon();
        });
    }
    fn remove_startup(&self) {
        let all: Vec<String> = self.chosen_startup().into_iter().map(|i| i.name).collect();
        let a = self.rc();
        task::spawn(async move {
            let title = t!("Убрать из автозагрузки?", "Remove from startup?", de: "Aus dem Autostart entfernen?", es: "¿Quitar del inicio?", fr: "Retirer du démarrage ?", pl: "Usunąć z autostartu?", pt: "Remover da inicialização?", it: "Rimuovere dall’avvio?", uk: "Прибрати з автозавантаження?", ja: "スタートアップから削除しますか？", zh: "从启动项中移除？");
            if sure(
                &a.w.win,
                title,
                &all.join(", "),
                &[
                    (cancel(), Kind::Plain),
                    (
                        t!("Удалить", "Delete", ar: "حذف", ja: "削除", pt: "Excluir", zh: "删除", es: "Eliminar", de: "Löschen", fr: "Supprimer", tr: "Sil", tw: "刪除", uk: "Видалити", pl: "Usuń"),
                        Kind::Danger,
                    ),
                ],
            )
            .await
                == Some(1)
            {
                a.each_startup(
                    sys::startup::remove,
                    t!("удалено", "removed", de: "entfernt", es: "quitado", fr: "retiré", pl: "usunięto", pt: "removido", it: "rimosso", uk: "видалено", ja: "削除しました", zh: "已移除"),
                );
            }
        });
    }
    fn act_rules(&self, act: Act) {
        let on = self.chosen_rules();
        let mut all = store::rules();
        match act {
            Act::RuleEdit => return on.first().and_then(|i| Some((*i, all.get(*i)?.clone()))).into_iter().for_each(|r| self.ask_rule(Some(r), String::new())),
            Act::RuleDelete => {
                let mut i = 0;
                all.retain(|_| (!on.contains(&i), i += 1).0);
                self.table.choose([]);
            }
            _ => {
                let to = !on.iter().all(|i| all.get(*i).is_some_and(|r| r.enabled));
                on.iter().for_each(|i| all.get_mut(*i).into_iter().for_each(|r| r.enabled = to));
            }
        }
        self.put_rules(all);
    }
    pub(super) fn put_rules(&self, all: Vec<Rule>) {
        store::set_rules(all.clone());
        self.data.borrow_mut().rules = all;
        self.rebuild();
    }
    fn act_session(&self, out: bool) {
        let Some(s) = self.chosen_session() else { return };
        let a = self.rc();
        task::spawn(async move {
            if out {
                let title = tf!("Завершить сеанс {}?", "Sign out {}?", de: "{} abmelden?", es: "¿Cerrar la sesión de {}?", fr: "Déconnecter {} ?", pl: "Wylogować {}?", pt: "Encerrar a sessão de {}?", it: "Disconnettere {}?", uk: "Завершити сеанс {}?", ja: "{} をサインアウトしますか？", zh: "注销 {}？", s.user);
                let text = t!("Все программы этого пользователя закроются. Несохранённое будет потеряно.", "All programs of this user close. What is not saved is lost.", de: "Alle Programme dieses Benutzers werden beendet. Nicht Gespeichertes geht verloren.", es: "Se cerrarán todos los programas de este usuario. Lo no guardado se perderá.", fr: "Tous les programmes de cet utilisateur se ferment. Ce qui n’est pas enregistré sera perdu.", pl: "Wszystkie programy tego użytkownika zostaną zamknięte. Niezapisane dane przepadną.", pt: "Todos os programas deste usuário serão fechados. O que não foi salvo será perdido.", it: "Tutti i programmi di questo utente si chiudono. Ciò che non è salvato andrà perso.", uk: "Усі програми цього користувача закриються. Незбережене буде втрачено.", ja: "このユーザーのすべてのプログラムが閉じます。保存していない内容は失われます。", zh: "该用户的所有程序都将关闭。未保存的内容将丢失。");
                let go = t!("Завершить сеанс", "Sign out", de: "Abmelden", es: "Cerrar sesión", fr: "Se déconnecter", pl: "Wyloguj", pt: "Sair", it: "Disconnetti", uk: "Вийти", ja: "サインアウト", zh: "注销");
                if ask(&a.w.win, &title, text, &[(cancel(), Kind::Plain), (go, Kind::Danger)]).await != Some(1) {
                    return;
                }
            }
            if let Ok(Err(e)) = task::background(move || if out { sys::users::sign_out(&s.id) } else { sys::users::lock(&s.id) }).await {
                a.toast(&e.text);
            }
        });
    }
    pub(super) fn forget(&self) {
        let a = self.rc();
        task::spawn(async move {
            let title = t!("Удалить журнал приложений?", "Delete the app history?", de: "App-Verlauf löschen?", es: "¿Borrar el historial de aplicaciones?", fr: "Effacer l’historique des applications ?", pl: "Usunąć historię aplikacji?", pt: "Apagar o histórico de aplicativos?", it: "Eliminare la cronologia delle app?", uk: "Видалити журнал програм?", ja: "アプリの履歴を削除しますか？", zh: "删除应用历史记录？");
            if sure(
                &a.w.win,
                title,
                "",
                &[
                    (cancel(), Kind::Plain),
                    (
                        t!("Удалить", "Delete", ar: "حذف", ja: "削除", pt: "Excluir", zh: "删除", es: "Eliminar", de: "Löschen", fr: "Supprimer", tr: "Sil", tw: "刪除", uk: "Видалити", pl: "Usuń"),
                        Kind::Danger,
                    ),
                ],
            )
            .await
                == Some(1)
            {
                let _ = task::background(store::forget).await;
                a.read_lists(true);
            }
        });
    }
    /// In our file manager if it is there, otherwise in the one of the system.
    pub(super) fn reveal(&self, path: PathBuf) {
        let a = self.rc();
        task::spawn(async move {
            if let Ok(Err(e)) = task::background(move || reveal(&path)).await {
                a.toast(&e);
            }
        });
    }
}

fn reveal(path: &Path) -> Result<(), String> {
    let beside = std::env::current_exe().ok().map(|e| e.with_file_name("smooth-files")).filter(|p| p.is_file());
    if let Some(files) = beside.or_else(|| glib::find_program_in_path("smooth-files")) {
        let words = [files.as_os_str(), "--select".as_ref(), path.as_os_str()].map(|w| glib::shell_quote(w).to_string_lossy().into_owned());
        if process::run(&words.join(" "), false).is_ok() {
            return Ok(());
        }
    }
    let show = || -> Result<(), glib::Error> {
        let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
        let what = (vec![gio::File::for_path(path).uri().to_string()], "").to_variant();
        let (name, at) = ("org.freedesktop.FileManager1", "/org/freedesktop/FileManager1");
        bus.call_sync(Some(name), at, name, "ShowItems", Some(&what), None, gio::DBusCallFlags::NONE, 5000, gio::Cancellable::NONE).map(|_| ())
    };
    show().map_err(|e| e.message().to_string())
}
