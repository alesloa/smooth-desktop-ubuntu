//! What can be done, as menus and as the buttons above the list.
use super::head::Button;
use super::*;
use crate::data::{Proc, State};
use crate::sys::process::ranks;
use smooth_kit::menu::{self, Item, Row as M};

/// What all of these have in common, `None` when they differ.
pub(super) fn shared<A, T: PartialEq>(all: &[A], of: impl Fn(&A) -> Option<T>) -> Option<T> {
    let first = of(all.first()?)?;
    all[1..].iter().all(|a| of(a).as_ref() == Some(&first)).then_some(first)
}

impl App {
    pub(super) fn open_menu(&self, on: &impl IsA<gtk::Widget>, x: f64, y: f64, rows: Vec<M<Act>>) {
        if rows.is_empty() {
            return;
        }
        self.menu.set(true);
        let (pick, closed) = (self.me.clone(), self.me.clone());
        let pop = menu::show(on, x, y, rows, move |act| pick.upgrade().into_iter().for_each(|a| a.act(act.clone())));
        pop.connect_closed(move |_| {
            if let Some(a) = closed.upgrade() {
                a.menu.set(false);
                a.left();
            }
        });
    }
    pub(super) fn open_more(&self, b: &gtk::Button) {
        self.open_menu(b, 0.0, b.height().into(), self.more_menu())
    }

    /// The processes of the chosen rows, each once.
    pub(super) fn chosen_procs(&self) -> Vec<Proc> {
        let pids: HashSet<u32> = self.table.chosen().iter().flat_map(|r| r.pids.iter().copied()).collect();
        self.data.borrow().snap.procs.iter().filter(|p| pids.contains(&p.pid)).cloned().collect()
    }

    pub(super) fn row_menu(&self) -> Vec<M<Act>> {
        let rows = self.table.chosen();
        let Some(first) = rows.first() else { return vec![] };
        let one = rows.len() == 1;
        let item = |text: &str, act: Act, sign: &'static str| Item::new(text, act).sign(sign);
        let copy = || {
            item(
                t!("Копировать", "Copy", ja: "コピー", pt: "Copiar", zh: "复制", es: "Copiar", de: "Kopieren", fr: "Copier", tr: "Kopyala", tw: "複製", uk: "Копіювати", pl: "Kopiuj", it: "Copia"),
                Act::CopyRows,
                "copy",
            )
            .keys("Ctrl+C")
        };
        let web = || {
            item(
                t!("Искать в интернете", "Search the web", ja: "Web で検索", pt: "Pesquisar na web", zh: "在线搜索", es: "Buscar en la web", de: "Im Web suchen", fr: "Rechercher sur le web", tr: "Web’de ara", tw: "線上搜尋", uk: "Шукати в інтернеті", pl: "Szukaj w sieci", it: "Cerca sul web"),
                Act::Web,
                "globe_search",
            )
        };
        let folder = || {
            item(
                t!("Открыть расположение файла", "Open file location", ar: "فتح موقع الملف", ja: "ファイルの場所を開く", pt: "Abrir local do arquivo", zh: "打开文件所在位置", es: "Abrir ubicación del archivo", de: "Dateispeicherort öffnen", fr: "Ouvrir l’emplacement du fichier", tr: "Dosya konumunu aç", tw: "開啟檔案位置", uk: "Відкрити розташування файлу", pl: "Otwórz lokalizację pliku"),
                Act::Folder,
                "folder_open",
            )
        };
        let about = || {
            item(t!("Свойства", "Properties", ja: "プロパティ", pt: "Propriedades", zh: "属性", es: "Propiedades", de: "Eigenschaften", fr: "Propriétés", tr: "Özellikler", tw: "內容", ko: "속성", uk: "Властивості", pl: "Właściwości"), Act::Properties, "info").keys("Alt+Enter")
        };
        let can = |act: &Act| self.can(act);
        match self.page.get() {
            page @ (Page::Processes | Page::Users | Page::Details) => {
                let procs = self.chosen_procs();
                let mut v: Vec<M<Act>> = vec![];
                if one && first.expandable {
                    v.push(Item::new(if first.expanded { t!("Свернуть", "Collapse", ar: "طيّ", ja: "折りたたむ", pt: "Recolher", zh: "折叠", es: "Contraer", de: "Zuklappen", fr: "Réduire", tr: "Daralt", tw: "摺疊", uk: "Згорнути", pl: "Zwiń") } else { t!("Развернуть", "Expand", ar: "توسيع", ja: "展開", pt: "Expandir", zh: "展开", es: "Expandir", de: "Aufklappen", fr: "Développer", tr: "Genişlet", tw: "展開", uk: "Розгорнути", pl: "Rozwiń") }, Act::Toggle(first.key.clone())).sign(if first.expanded { "chevron_up" } else { "chevron_down" }).into());
                    v.push(M::Line);
                }
                if let (Page::Users, 0, true) = (page, first.depth, one) {
                    if self.chosen_session().is_some() {
                        v.push(item(t!("Заблокировать", "Lock", de: "Sperren", es: "Bloquear", fr: "Verrouiller", pl: "Zablokuj", pt: "Bloquear", it: "Blocca", uk: "Заблокувати", ja: "ロック", zh: "锁定"), Act::Lock, "lock_closed").into());
                        v.push(item(t!("Завершить сеанс", "Sign out", de: "Abmelden", es: "Cerrar sesión", fr: "Se déconnecter", pl: "Wyloguj", pt: "Sair", it: "Disconnetti", uk: "Вийти", ja: "サインアウト", zh: "注销"), Act::SignOut, "sign_out").danger().into());
                        v.push(M::Line);
                    }
                }
                v.push(item(t!("Снять задачу", "End task", ar: "إنهاء المهمة", ja: "タスクの終了", pt: "Finalizar tarefa", zh: "结束任务", es: "Finalizar tarea", de: "Task beenden", fr: "Terminer la tâche", tr: "Görevi sonlandır", tw: "結束工作", uk: "Зняти завдання", pl: "Zakończ zadanie"), Act::End, "dismiss").keys("Del").into());
                v.push(item(t!("Завершить принудительно", "End by force", de: "Sofort beenden", es: "Forzar cierre", fr: "Forcer l’arrêt", pl: "Wymuś zakończenie", pt: "Forçar encerramento", it: "Termina subito", uk: "Завершити примусово", ja: "強制終了", zh: "强制结束"), Act::EndNow, "dismiss_circle").keys("Shift+Del").into());
                v.push(item(t!("Завершить дерево процессов", "End process tree", ar: "إنهاء شجرة العمليات", ja: "プロセス ツリーの終了", pt: "Finalizar árvore de processos", zh: "结束进程树", es: "Finalizar árbol de procesos", de: "Prozessstruktur beenden", fr: "Terminer l’arborescence des processus", tr: "İşlem ağacını sonlandır", tw: "結束處理程序樹狀目錄", uk: "Завершити дерево процесів", pl: "Zakończ drzewo procesów"), Act::EndTree, "delete").into());
                v.push(item(t!("Режим эффективности", "Efficiency mode", ar: "وضع الكفاءة", ja: "効率モード", pt: "Modo de eficiência", zh: "能效模式", es: "Modo de eficiencia", de: "Effizienzmodus", fr: "Mode d’efficacité", tr: "Verimlilik modu", tw: "效率模式", uk: "Режим ефективності", pl: "Tryb wydajności"), Act::Efficiency, "leaf_two").checked_sign(procs.iter().all(|p| p.nice >= model::LOW)).into());
                let stopped = shared(&procs, |p| Some(p.state == State::Stopped));
                v.push(item(t!("Приостановить", "Suspend", ar: "تعليق", ja: "中断", pt: "Suspender", zh: "挂起", es: "Suspender", de: "Anhalten", fr: "Suspendre", tr: "Askıya al", tw: "暫停", uk: "Призупинити", pl: "Wstrzymaj"), Act::Stop(true), "pause").enabled(stopped != Some(true)).into());
                v.push(item(t!("Возобновить", "Resume", ar: "استئناف", ja: "再開", pt: "Retomar", zh: "继续", es: "Reanudar", de: "Fortsetzen", fr: "Reprendre", tr: "Devam ettir", tw: "繼續", uk: "Продовжити", pl: "Wznów"), Act::Stop(false), "play").enabled(stopped != Some(false)).into());
                v.push(M::Line);
                let nice = shared(&procs, |p| Some(p.nice));
                v.push(Item::more(t!("Приоритет", "Priority", ar: "الأولوية", ja: "優先度", pt: "Prioridade", zh: "优先级", es: "Prioridad", de: "Priorität", fr: "Priorité", tr: "Öncelik", tw: "優先順序", uk: "Пріоритет", pl: "Priorytet"), ranks().iter().map(|r| Item::new(r.0, Act::Rank(r.1)).checked(nice == Some(r.1)).into()).collect()).sign("arrow_sort").into());
                let (all, mine) = (std::thread::available_parallelism().map_or(1, |n| n.get()), shared(&procs, |p| Some(sys::process::cores(p.pid))));
                let on = |n: usize| mine.as_ref().is_some_and(|c| c.len() == n);
                v.push(
                    Item::more(
                        t!("Ядра процессора", "CPU cores", ar: "أنوية CPU", ja: "CPU コア", pt: "Núcleos da CPU", zh: "CPU 核心", es: "Núcleos de CPU", de: "CPU-Kerne", fr: "Cœurs du processeur", tr: "CPU çekirdekleri", tw: "CPU 核心", uk: "Ядра процесора", pl: "Rdzenie procesora"),
                        vec![
                            Item::new(t!("Все ядра", "All cores", ar: "كل الأنوية", ja: "すべてのコア", pt: "Todos os núcleos", zh: "所有核心", es: "Todos los núcleos", de: "Alle Kerne", fr: "Tous les cœurs", tr: "Tüm çekirdekler", tw: "所有核心", uk: "Усі ядра", pl: "Wszystkie rdzenie"), Act::Cores(Some((0..all).collect()))).checked(on(all)).into(),
                            Item::new(t!("Только половина ядер", "Half of the cores only", ar: "نصف الأنوية فقط", ja: "コアの半分のみ", pt: "Apenas metade dos núcleos", zh: "仅一半核心", es: "Solo la mitad de los núcleos", de: "Nur die Hälfte der Kerne", fr: "La moitié des cœurs uniquement", tr: "Çekirdeklerin yalnızca yarısı", tw: "僅使用一半核心", uk: "Лише половина ядер", pl: "Tylko połowa rdzeni"), Act::Cores(Some((0..all.div_ceil(2)).collect()))).checked(all > 1 && on(all.div_ceil(2))).into(),
                            Item::new(t!("Выбрать…", "Choose…", de: "Auswählen…", es: "Elegir…", fr: "Choisir…", pl: "Wybierz…", pt: "Escolher…", it: "Scegli…", uk: "Вибрати…", ja: "選択…", zh: "选择…"), Act::Cores(None)).into(),
                        ],
                    )
                    .sign("developer_board")
                    .into(),
                );
                v.push(M::Line);
                v.push(folder().enabled(procs.iter().any(|p| p.exe.is_some())).into());
                if page != Page::Details {
                    v.push(item(t!("Перейти к подробностям", "Go to details", ja: "詳細の表示", pt: "Ir para detalhes", zh: "转到详细信息", es: "Ir a detalles", de: "Zu Details wechseln", fr: "Accéder aux détails", tr: "Ayrıntılara git", tw: "移至詳細資料", ko: "세부 정보로 이동", uk: "Перейти до подробиць", pl: "Przejdź do szczegółów"), Act::Details, "text_bullet_list").into());
                }
                v.push(item(t!("Перейти к службе", "Go to service", de: "Zum Dienst wechseln", es: "Ir al servicio", fr: "Accéder au service", pl: "Przejdź do usługi", pt: "Ir para o serviço", it: "Vai al servizio", uk: "Перейти до служби", ja: "サービスへ移動", zh: "转到服务"), Act::Service, "settings_cog_multiple").enabled(can(&Act::Service)).into());
                v.push(web().into());
                v.push(copy().into());
                v.push(item(t!("Копировать командную строку", "Copy command line", ar: "نسخ سطر الأوامر", ja: "コマンド ラインをコピー", pt: "Copiar linha de comando", zh: "复制命令行", es: "Copiar línea de comandos", de: "Befehlszeile kopieren", fr: "Copier la ligne de commande", tr: "Komut satırını kopyala", tw: "複製命令列", uk: "Копіювати командний рядок", pl: "Kopiuj wiersz polecenia"), Act::CopyCommand, "window_console").into());
                v.push(about().enabled(!procs.is_empty()).into());
                if let Some(name) = self.rule_name(&procs) {
                    let now = store::rules().into_iter().find(|r| r.program == name && r.above <= 0.0).and_then(|r| r.nice);
                    let mut sub: Vec<M<Act>> = vec![
                        item(t!("Правило: понижать приоритет при ЦП > 25% дольше 60 с", "Rule: lower priority when CPU > 25% for over 60 s", ar: "قاعدة: خفض الأولوية عند CPU > 25% لأكثر من 60 s", ja: "ルール: CPU が 60 秒を超えて 25% を超えたら優先度を下げる", pt: "Regra: reduzir a prioridade quando a CPU > 25% por mais de 60 s", zh: "规则：CPU 超过 25% 持续 60 秒以上时降低优先级", es: "Regla: bajar la prioridad si la CPU supera el 25% durante más de 60 s", de: "Regel: Priorität senken, wenn CPU > 25 % länger als 60 s", fr: "Règle : réduire la priorité si le processeur dépasse 25 % pendant plus de 60 s", tr: "Kural: CPU 60 saniyeden uzun süre %25'i aşarsa önceliği düşür", tw: "規則：當 CPU > 25% 持續超過 60 秒時降低優先順序", uk: "Правило: знижувати пріоритет, якщо ЦП > 25% довше 60 с", pl: "Reguła: obniż priorytet, gdy CPU > 25% przez ponad 60 s"), Act::RuleLower, "arrow_down").into(),
                        item(t!("Правило: уведомлять при ЦП > 25% дольше 60 с", "Rule: notify when CPU > 25% for over 60 s", ar: "قاعدة: الإشعار عند CPU > 25% لأكثر من 60 s", ja: "ルール: CPU が 60 秒を超えて 25% を超えたら通知する", pt: "Regra: avisar quando a CPU > 25% por mais de 60 s", zh: "规则：CPU 超过 25% 持续 60 秒以上时通知", es: "Regla: avisar si la CPU supera el 25% durante más de 60 s", de: "Regel: benachrichtigen, wenn CPU > 25 % länger als 60 s", fr: "Règle : avertir si le processeur dépasse 25 % pendant plus de 60 s", tr: "Kural: CPU 60 saniyeden uzun süre %25'i aşarsa bildir", tw: "規則：當 CPU > 25% 持續超過 60 秒時通知", uk: "Правило: сповіщати, якщо ЦП > 25% довше 60 с", pl: "Reguła: powiadom, gdy CPU > 25% przez ponad 60 s"), Act::RuleNotify, "alert").into(),
                        item(t!("Другое правило…", "Another rule…", de: "Andere Regel…", es: "Otra regla…", fr: "Autre règle…", pl: "Inna reguła…", pt: "Outra regra…", it: "Altra regola…", uk: "Інше правило…", ja: "別のルール…", zh: "其他规则…"), Act::RuleNew(name), "add").into(),
                        M::Line,
                        M::Head(t!("Всегда использовать приоритет", "Always use priority", ar: "استخدام الأولوية دائمًا", ja: "常に使用する優先度", pt: "Sempre usar prioridade", zh: "始终使用优先级", es: "Usar siempre la prioridad", de: "Priorität immer verwenden", fr: "Toujours utiliser la priorité", tr: "Her zaman bu önceliği kullan", tw: "一律使用優先順序", ko: "항상 우선순위 사용", uk: "Завжди використовувати пріоритет", pl: "Zawsze używaj priorytetu").into()),
                    ];
                    sub.extend(ranks().iter().map(|r| M::from(Item::new(r.0, Act::RuleRank(r.1)).checked(now == Some(r.1)))));
                    v.push(M::Line);
                    v.push(Item::more(t!("Правила", "Rules", ar: "القواعد", ja: "ルール", pt: "Regras", zh: "规则", es: "Reglas", de: "Regeln", fr: "Règles", tr: "Kurallar", tw: "規則", uk: "Правила", pl: "Reguły"), sub).sign("warning").into());
                }
                v
            }
            Page::Services => {
                let on = self.chosen_services().iter().all(|s| s.start == "enabled");
                vec![
                    item(t!("Запустить службу", "Start service", ar: "بدء الخدمة", ja: "サービスを開始", pt: "Iniciar serviço", zh: "启动服务", es: "Iniciar servicio", de: "Dienst starten", fr: "Démarrer le service", tr: "Hizmeti başlat", tw: "啟動服務", uk: "Запустити службу", pl: "Uruchom usługę"), Act::ServiceDo(sys::services::Do::Start), "play").enabled(can(&Act::ServiceDo(sys::services::Do::Start))).into(),
                    item(t!("Остановить службу", "Stop service", ar: "إيقاف الخدمة", ja: "サービスを停止", pt: "Parar serviço", zh: "停止服务", es: "Detener servicio", de: "Dienst beenden", fr: "Arrêter le service", tr: "Hizmeti durdur", tw: "停止服務", uk: "Зупинити службу", pl: "Zatrzymaj usługę"), Act::ServiceDo(sys::services::Do::Stop), "stop").enabled(can(&Act::ServiceDo(sys::services::Do::Stop))).into(),
                    item(t!("Перезапустить службу", "Restart service", de: "Dienst neu starten", es: "Reiniciar servicio", fr: "Redémarrer le service", pl: "Uruchom usługę ponownie", pt: "Reiniciar serviço", it: "Riavvia servizio", uk: "Перезапустити службу", ja: "サービスの再起動", zh: "重启服务"), Act::ServiceDo(sys::services::Do::Restart), "arrow_clockwise").enabled(can(&Act::ServiceDo(sys::services::Do::Restart))).into(),
                    M::Line,
                    Item::new(t!("Запускать с системой", "Start with the computer", de: "Mit dem Computer starten", es: "Iniciar con el equipo", fr: "Démarrer avec l’ordinateur", pl: "Uruchamiaj z komputerem", pt: "Iniciar com o computador", it: "Avvia con il computer", uk: "Запускати із системою", ja: "起動時に開始", zh: "随系统启动"), Act::ServiceDo(if on { sys::services::Do::Disable } else { sys::services::Do::Enable }))
                        .checked(on)
                        .enabled(self.chosen_services().iter().all(|s| matches!(s.start.as_str(), "enabled" | "disabled")))
                        .into(),
                    M::Line,
                    item(t!("Перейти к подробностям", "Go to details", ja: "詳細の表示", pt: "Ir para detalhes", zh: "转到详细信息", es: "Ir a detalles", de: "Zu Details wechseln", fr: "Accéder aux détails", tr: "Ayrıntılara git", tw: "移至詳細資料", ko: "세부 정보로 이동", uk: "Перейти до подробиць", pl: "Przejdź do szczegółów"), Act::Details, "text_bullet_list").enabled(!first.pids.is_empty()).into(),
                    item(t!("Журнал", "Log", de: "Protokoll", es: "Registro", fr: "Journal", pl: "Dziennik", pt: "Registro", it: "Registro", uk: "Журнал", ja: "ログ", zh: "日志"), Act::Log, "document_text").enabled(one).into(),
                    web().into(),
                    copy().into(),
                ]
            }
            Page::Startup => {
                let own = self.chosen_startup().iter().all(|i| i.file.starts_with(glib::user_config_dir()));
                vec![
                    item(t!("Включить", "Enable", ar: "تمكين", ja: "有効にする", pt: "Ativar", zh: "启用", es: "Habilitar", de: "Aktivieren", fr: "Activer", tr: "Etkinleştir", tw: "啟用", uk: "Увімкнути", pl: "Włącz"), Act::Startup(true), "checkmark").enabled(can(&Act::Startup(true))).into(),
                    item(t!("Отключить", "Disable", ar: "تعطيل", ja: "無効にする", pt: "Desativar", zh: "禁用", es: "Deshabilitar", de: "Deaktivieren", fr: "Désactiver", tr: "Devre dışı bırak", tw: "停用", uk: "Вимкнути", pl: "Wyłącz"), Act::Startup(false), "dismiss").enabled(can(&Act::Startup(false))).into(),
                    M::Line,
                    folder().into(),
                    web().into(),
                    copy().into(),
                    M::Line,
                    item(t!("Убрать из автозагрузки", "Remove from startup", de: "Aus dem Autostart entfernen", es: "Quitar del inicio", fr: "Retirer du démarrage", pl: "Usuń z autostartu", pt: "Remover da inicialização", it: "Rimuovi dall’avvio", uk: "Прибрати з автозавантаження", ja: "スタートアップから削除", zh: "从启动项中移除"), Act::StartupRemove, "delete").danger().enabled(own).into(),
                ]
            }
            Page::Rules => vec![
                Item::new(t!("Включено", "Enabled", ar: "مفعّل", ja: "有効", pt: "Ativada", zh: "已启用", es: "Activada", de: "Aktiviert", fr: "Activée", tr: "Etkin", tw: "已啟用", ko: "사용", uk: "Увімкнено", pl: "Włączone"), Act::RuleToggle).checked(self.chosen_rules().iter().all(|i| self.data.borrow().rules.get(*i).is_some_and(|r| r.enabled))).into(),
                item(t!("Изменить…", "Change…", de: "Ändern…", es: "Cambiar…", fr: "Modifier…", pl: "Zmień…", pt: "Alterar…", it: "Modifica…", uk: "Змінити…", ja: "変更…", zh: "更改…"), Act::RuleEdit, "edit").enabled(one).into(),
                M::Line,
                item(t!("Удалить правило", "Delete rule", ar: "حذف القاعدة", ja: "ルールを削除", pt: "Excluir regra", zh: "删除规则", es: "Eliminar regla", de: "Regel löschen", fr: "Supprimer la règle", tr: "Kuralı sil", tw: "刪除規則", uk: "Видалити правило", pl: "Usuń regułę"), Act::RuleDelete, "delete").keys("Del").danger().into(),
            ],
            Page::History => vec![copy().into(), web().into()],
            Page::Minutes => vec![copy().into()],
            _ => vec![],
        }
    }

    fn more_menu(&self) -> Vec<M<Act>> {
        let (page, every) = (self.page.get(), self.settings.borrow().every);
        let mut v: Vec<M<Act>> = vec![Item::new(t!("Запустить новую задачу", "Run new task", ar: "تشغيل مهمة جديدة", ja: "新しいタスクの実行", pt: "Executar nova tarefa", zh: "运行新任务", es: "Ejecutar nueva tarea", de: "Neuen Task ausführen", fr: "Exécuter une nouvelle tâche", tr: "Yeni görev çalıştır", tw: "執行新工作", uk: "Запустити нове завдання", pl: "Uruchom nowe zadanie"), Act::Run).sign("add").keys("Ctrl+N").into()];
        if page == Page::Startup {
            v.push(Item::new(t!("Добавить программу…", "Add a program…", de: "Programm hinzufügen…", es: "Agregar un programa…", fr: "Ajouter un programme…", pl: "Dodaj program…", pt: "Adicionar um programa…", it: "Aggiungi un programma…", uk: "Додати програму…", ja: "プログラムを追加…", zh: "添加程序…"), Act::StartupAdd).sign("rocket").into());
        }
        v.push(Item::new(t!("Экспорт в CSV", "Export to CSV", ar: "تصدير إلى CSV", ja: "CSV にエクスポート", pt: "Exportar para CSV", zh: "导出为 CSV", es: "Exportar a CSV", de: "Als CSV exportieren", fr: "Exporter au format CSV", tr: "CSV'ye aktar", tw: "匯出為 CSV", uk: "Експорт у CSV", pl: "Eksportuj do CSV"), Act::Export).sign("save").into());
        v.push(M::Line);
        if matches!(page, Page::Processes | Page::Users) {
            v.push(Item::new(t!("Развернуть всё", "Expand all", de: "Alle erweitern", es: "Expandir todo", fr: "Tout développer", pl: "Rozwiń wszystko", pt: "Expandir tudo", it: "Espandi tutto", uk: "Розгорнути все", ja: "すべて展開", zh: "全部展开"), Act::Open(true)).sign("chevron_down").into());
            v.push(Item::new(t!("Свернуть всё", "Collapse all", de: "Alle reduzieren", es: "Contraer todo", fr: "Tout réduire", pl: "Zwiń wszystko", pt: "Recolher tudo", it: "Comprimi tutto", uk: "Згорнути все", ja: "すべて折りたたむ", zh: "全部折叠"), Act::Open(false)).sign("chevron_up").into());
            v.push(Item::new(t!("Приложения отдельно", "Apps and background apart", de: "Apps und Hintergrund getrennt", es: "Separar apps y segundo plano", fr: "Séparer applications et arrière-plan", pl: "Aplikacje osobno", pt: "Separar apps e segundo plano", it: "Separa app e background", uk: "Програми окремо", ja: "アプリとバックグラウンドを分ける", zh: "分开显示应用和后台"), Act::Sections).checked(self.settings.borrow().sections).into());
            v.push(M::Line);
        }
        if page.listed() == Page::History {
            let days = |n: u32, text: &str| M::from(Item::new(text, Act::Days(n)).checked(page == Page::History && self.days.get() == n));
            v.push(days(1, t!("Сегодня", "Today", de: "Heute", es: "Hoy", fr: "Aujourd’hui", pl: "Dzisiaj", pt: "Hoje", it: "Oggi", uk: "Сьогодні", ja: "今日", zh: "今天")));
            v.push(days(7, t!("7 дней", "7 days", de: "7 Tage", es: "7 días", fr: "7 jours", pl: "7 dni", pt: "7 dias", it: "7 giorni", uk: "7 днів", ja: "7 日間", zh: "7 天")));
            v.push(days(30, t!("30 дней", "30 days", de: "30 Tage", es: "30 días", fr: "30 jours", pl: "30 dni", pt: "30 dias", it: "30 giorni", uk: "30 днів", ja: "30 日間", zh: "30 天")));
            v.push(Item::new(t!("По минутам", "Minute by minute", de: "Minute für Minute", es: "Minuto a minuto", fr: "Minute par minute", pl: "Minuta po minucie", pt: "Minuto a minuto", it: "Minuto per minuto", uk: "За хвилинами", ja: "1 分ごと", zh: "按分钟"), Act::Go(Page::Minutes)).checked(page == Page::Minutes).into());
            v.push(Item::new(t!("Удалить журнал", "Delete the history", de: "Verlauf löschen", es: "Borrar el historial", fr: "Effacer l’historique", pl: "Usuń historię", pt: "Apagar o histórico", it: "Elimina la cronologia", uk: "Видалити журнал", ja: "履歴を削除", zh: "删除历史记录"), Act::Forget).sign("history_dismiss").danger().into());
            v.push(M::Line);
        }
        let speed = |ms: u64, text: &str| M::from(Item::new(text, Act::Speed(ms)).checked(every == ms));
        v.push(Item::new(t!("Обновить сейчас", "Refresh now", ar: "التحديث الآن", ja: "今すぐ更新", pt: "Atualizar agora", zh: "立即刷新", es: "Actualizar ahora", de: "Jetzt aktualisieren", fr: "Actualiser maintenant", tr: "Şimdi yenile", tw: "立即重新整理", uk: "Оновити зараз", pl: "Odśwież teraz"), Act::Refresh).sign("arrow_clockwise").keys("F5").into());
        v.push(Item::more(t!("Частота обновления", "Update speed", ar: "سرعة التحديث", ja: "更新頻度", pt: "Velocidade de atualização", zh: "更新速度", es: "Velocidad de actualización", de: "Aktualisierungsgeschwindigkeit", fr: "Vitesse de mise à jour", tr: "Güncelleme hızı", tw: "更新速度", uk: "Частота оновлення", pl: "Szybkość aktualizacji"), vec![speed(500, t!("Высокая", "High", ar: "عالية", ja: "高", pt: "Alta", zh: "高", es: "Alta", de: "Hoch", fr: "Élevée", tr: "Yüksek", tw: "高", uk: "Висока", pl: "Wysoki")), speed(1000, t!("Обычная", "Normal", ar: "عادي", ja: "標準", pt: "Normal", zh: "正常", es: "Normal", de: "Normal", fr: "Normale", tr: "Normal", tw: "一般", uk: "Звичайна", pl: "Normalna")), speed(4000, t!("Низкая", "Low", ar: "منخفضة", ja: "低", pt: "Baixa", zh: "低", es: "Baja", de: "Niedrig", fr: "Faible", tr: "Düşük", tw: "低", uk: "Низька", pl: "Niski")), speed(0, t!("Приостановлено", "Paused", ar: "متوقف مؤقتًا", ja: "一時停止", pt: "Pausado", zh: "已暂停", es: "En pausa", de: "Angehalten", fr: "Suspendu", tr: "Duraklatıldı", tw: "已暫停", uk: "Призупинено", pl: "Wstrzymane"))]).sign("timer").into());
        v.push(M::Line);
        v.push(Item::new(t!("Параметры", "Settings", ar: "الإعدادات", ja: "設定", pt: "Configurações", zh: "设置", es: "Configuración", de: "Einstellungen", fr: "Paramètres", tr: "Ayarlar", tw: "設定", uk: "Параметри", pl: "Ustawienia"), Act::Go(Page::Settings)).sign("settings").into());
        v
    }

    pub(super) fn buttons(&self, p: Page) -> Vec<Button> {
        let b = |act, text, sign| Button { act, text, sign };
        let (run, end) = (
            || {
                b(
                    Act::Run,
                    t!("Запустить новую задачу", "Run new task", ar: "تشغيل مهمة جديدة", ja: "新しいタスクの実行", pt: "Executar nova tarefa", zh: "运行新任务", es: "Ejecutar nueva tarea", de: "Neuen Task ausführen", fr: "Exécuter une nouvelle tâche", tr: "Yeni görev çalıştır", tw: "執行新工作", uk: "Запустити нове завдання", pl: "Uruchom nowe zadanie"),
                    "add",
                )
            },
            || {
                b(
                    Act::End,
                    t!("Снять задачу", "End task", ar: "إنهاء المهمة", ja: "タスクの終了", pt: "Finalizar tarefa", zh: "结束任务", es: "Finalizar tarea", de: "Task beenden", fr: "Terminer la tâche", tr: "Görevi sonlandır", tw: "結束工作", uk: "Зняти завдання", pl: "Zakończ zadanie"),
                    "dismiss",
                )
            },
        );
        let mut v = match p {
            Page::Processes => vec![
                run(),
                end(),
                b(
                    Act::Efficiency,
                    t!("Режим эффективности", "Efficiency mode", ar: "وضع الكفاءة", ja: "効率モード", pt: "Modo de eficiência", zh: "能效模式", es: "Modo de eficiencia", de: "Effizienzmodus", fr: "Mode d’efficacité", tr: "Verimlilik modu", tw: "效率模式", uk: "Режим ефективності", pl: "Tryb wydajności"),
                    "leaf_two",
                ),
            ],
            Page::Users => vec![end()],
            Page::Details => vec![run(), end()],
            Page::Services => vec![
                b(
                    Act::ServiceDo(sys::services::Do::Start),
                    t!("Запустить", "Start", ar: "ابدأ", ja: "開始", pt: "Iniciar", zh: "启动", es: "Iniciar", de: "Starten", fr: "Démarrer", tr: "Başlat", tw: "啟動", uk: "Запустити", pl: "Uruchom"),
                    "play",
                ),
                b(
                    Act::ServiceDo(sys::services::Do::Stop),
                    t!("Остановить", "Stop", ar: "إيقاف", ja: "停止", pt: "Parar", zh: "停止", es: "Detener", de: "Beenden", fr: "Arrêter", tr: "Durdur", tw: "停止", uk: "Зупинити", pl: "Zatrzymaj"),
                    "stop",
                ),
                b(
                    Act::ServiceDo(sys::services::Do::Restart),
                    t!("Перезапустить", "Restart", ar: "إعادة التشغيل", ja: "再起動", pt: "Reiniciar", zh: "重新启动", es: "Reiniciar", de: "Neu starten", fr: "Redémarrer", tr: "Yeniden başlat", tw: "重新啟動", ko: "다시 시작", uk: "Перезапустити", pl: "Uruchom ponownie"),
                    "arrow_clockwise",
                ),
            ],
            Page::Startup => vec![
                b(
                    Act::Startup(true),
                    t!("Включить", "Enable", ar: "تمكين", ja: "有効にする", pt: "Ativar", zh: "启用", es: "Habilitar", de: "Aktivieren", fr: "Activer", tr: "Etkinleştir", tw: "啟用", uk: "Увімкнути", pl: "Włącz"),
                    "checkmark",
                ),
                b(
                    Act::Startup(false),
                    t!("Отключить", "Disable", ar: "تعطيل", ja: "無効にする", pt: "Desativar", zh: "禁用", es: "Deshabilitar", de: "Deaktivieren", fr: "Désactiver", tr: "Devre dışı bırak", tw: "停用", uk: "Вимкнути", pl: "Wyłącz"),
                    "dismiss",
                ),
            ],
            Page::Rules => vec![
                b(
                    Act::RuleNew(String::new()),
                    t!("Новое правило", "New rule", de: "Neue Regel", es: "Nueva regla", fr: "Nouvelle règle", pl: "Nowa reguła", pt: "Nova regra", it: "Nuova regola", uk: "Нове правило", ja: "新しいルール", zh: "新建规则"),
                    "add",
                ),
                b(
                    Act::RuleDelete,
                    t!("Удалить правило", "Delete rule", ar: "حذف القاعدة", ja: "ルールを削除", pt: "Excluir regra", zh: "删除规则", es: "Eliminar regla", de: "Regel löschen", fr: "Supprimer la règle", tr: "Kuralı sil", tw: "刪除規則", uk: "Видалити правило", pl: "Usuń regułę"),
                    "delete",
                ),
            ],
            _ => vec![],
        };
        v.push(b(Act::More, "", "more_horizontal"));
        v
    }
    pub(super) fn update_buttons(&self) {
        self.head.enable(|a| self.can(a));
    }
    /// Whether there is anything to do: a running service cannot be started, an enabled entry not enabled.
    fn can(&self, a: &Act) -> bool {
        use sys::services::Do;
        let some = || !self.table.chosen().is_empty();
        match a {
            Act::ServiceDo(what) => self.chosen_services().iter().any(|s| match what {
                Do::Start => !s.running,
                Do::Stop | Do::Restart => s.running,
                Do::Enable => s.start == "disabled",
                Do::Disable => s.start == "enabled",
            }),
            Act::Startup(on) => self.chosen_startup().iter().any(|i| i.enabled != *on),
            Act::End | Act::Efficiency | Act::RuleDelete => some(),
            Act::Service => self.chosen_service_key().is_some(),
            _ => true,
        }
    }
}

/// A mark in place of the sign when it is on.
trait Marked {
    fn checked_sign(self, on: bool) -> Self;
}
impl Marked for Item<Act> {
    fn checked_sign(mut self, on: bool) -> Self {
        if on {
            self.sign = None;
            self.checked = Some(true);
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::shared;

    #[test]
    fn a_menu_marks_only_what_all_have_in_common() {
        let class = |p: &u32| (*p < 10).then_some(*p / 5);
        assert_eq!(shared(&[1, 2, 3], class), Some(0));
        assert_eq!(shared(&[1, 7], class), None);
        assert_eq!(shared(&[1, 12], class), None, "one that cannot be read");
        assert_eq!(shared(&[], class), None);
    }
}
