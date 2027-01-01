//! The texts of the window, as the original has them.
use smooth_kit::{t, tf, Lang};

pub fn back() -> &'static str {
    t!("Назад", "Back", ar: "رجوع", ja: "戻る", pt: "Voltar", zh: "返回", cs: "Zpět", es: "Volver", de: "Zurück", fr: "Retour", tr: "Geri", tw: "返回", ko: "뒤로", uk: "Назад", pl: "Wstecz")
}
pub fn forward() -> &'static str {
    t!("Вперёд", "Forward", ar: "إلى الأمام", ja: "進む", pt: "Avançar", zh: "前进", es: "Adelante", de: "Vorwärts", fr: "Suivant", tr: "İleri", tw: "下一頁", uk: "Уперед", pl: "Dalej")
}
pub fn up() -> &'static str {
    t!("Вверх", "Up", ar: "إلى الأعلى", ja: "上へ", pt: "Acima", zh: "向上一级", es: "Subir", de: "Nach oben", fr: "Monter", tr: "Yukarı", tw: "上一層", uk: "Угору", pl: "W górę")
}
pub fn reload() -> &'static str {
    t!("Обновить", "Refresh", ar: "التحديث", ja: "最新の情報に更新", pt: "Atualizar", zh: "刷新", es: "Actualizar", de: "Aktualisieren", fr: "Actualiser", tr: "Yenile", tw: "重新整理", uk: "Оновити", pl: "Odśwież")
}
pub fn new() -> &'static str {
    t!("Создать", "New", ar: "جديد", ja: "新規作成", pt: "Novo", zh: "新建", es: "Nuevo", de: "Neu", fr: "Nouveau", tr: "Yeni", tw: "新增", ko: "새로 만들기", uk: "Створити", pl: "Nowy")
}
pub fn search() -> &'static str {
    t!("Поиск", "Search", ar: "البحث", ja: "検索", pt: "Pesquisar", zh: "搜索", es: "Buscar", de: "Suchen", fr: "Rechercher", tr: "Ara", tw: "搜尋", uk: "Пошук", pl: "Szukaj")
}
pub fn view() -> &'static str {
    t!("Просмотр", "View", ar: "عرض", ja: "表示", pt: "Exibir", zh: "查看", es: "Ver", de: "Ansicht", fr: "Affichage", tr: "Görünüm", tw: "檢視", ko: "보기", uk: "Перегляд", pl: "Widok")
}
pub fn more() -> &'static str {
    t!("Меню папки", "Folder menu", ja: "フォルダー メニュー", pt: "Menu da pasta", zh: "文件夹菜单", es: "Menú de carpeta", de: "Ordner-Menü", fr: "Menu du dossier", tr: "Klasör menüsü", tw: "資料夾功能表", uk: "Меню теки", ar: "قائمة المجلد", pl: "Menu folderu")
}
pub fn scope() -> &'static str {
    t!("Область поиска (нажмите для смены)", "Search scope (click to switch)", ja: "検索範囲（クリックして切替）", pt: "Escopo da pesquisa (clique para alternar)", zh: "搜索范围（点击切换）", es: "Ámbito de búsqueda (clic para cambiar)", de: "Suchbereich (Klick zum Wechseln)", fr: "Portée de recherche (cliquer pour changer)", tr: "Arama kapsamı (değiştirmek için tıklayın)", tw: "搜尋範圍（按一下即可切換）", ko: "검색 범위 (클릭하여 전환)", uk: "Область пошуку (натисніть для зміни)", ar: "نطاق البحث (انقر للتبديل)", pl: "Zakres wyszukiwania (kliknij, aby zmienić)")
}
pub fn details() -> &'static str {
    t!("Панель сведений", "Details pane", ja: "詳細ウィンドウ", pt: "Painel de detalhes", zh: "详细信息窗格", es: "Panel de detalles", de: "Detailbereich", fr: "Volet Détails", tr: "Ayrıntılar bölmesi", tw: "詳細資料窗格", ko: "세부 정보 창", uk: "Панель відомостей", ar: "جزء التفاصيل", pl: "Okienko szczegółów")
}
pub fn tabs_prev() -> &'static str {
    t!("Предыдущие вкладки", "Previous tabs", ar: "علامات التبويب السابقة", ja: "前のタブ", pt: "Guias anteriores", zh: "前面的标签页", cs: "Předchozí karty", es: "Pestañas anteriores", de: "Vorherige Tabs", fr: "Onglets précédents", tr: "Önceki sekmeler", tw: "較早的分頁", ko: "이전 탭", uk: "Попередні вкладки", pl: "Poprzednie karty")
}
pub fn tabs_next() -> &'static str {
    t!("Следующие вкладки", "Next tabs", ar: "علامات التبويب التالية", ja: "次のタブ", pt: "Próximas guias", zh: "后面的标签页", cs: "Další karty", es: "Pestañas siguientes", de: "Nächste Tabs", fr: "Onglets suivants", tr: "Sonraki sekmeler", tw: "後續的分頁", ko: "다음 탭", uk: "Наступні вкладки", pl: "Następne karty")
}
pub fn new_tab() -> &'static str {
    t!("Новая вкладка", "New tab", ja: "新しいタブ", pt: "Nova guia", zh: "新建标签页", es: "Nueva pestaña", de: "Neuer Tab", fr: "Nouvel onglet", tr: "Yeni sekme", tw: "新增分頁", uk: "Нова вкладка", ar: "علامة تبويب جديدة", pl: "Nowa karta")
}
pub fn cut() -> &'static str {
    t!("Вырезать", "Cut", ar: "قص", ja: "切り取り", pt: "Recortar", zh: "剪切", es: "Cortar", de: "Ausschneiden", fr: "Couper", tw: "剪下", uk: "Вирізати", pl: "Wytnij")
}
pub fn copy() -> &'static str {
    t!("Копировать", "Copy", ar: "نسخ", ja: "コピー", pt: "Copiar", zh: "复制", es: "Copiar", de: "Kopieren", fr: "Copier", tr: "Kopyala", tw: "複製", ko: "복사", uk: "Копіювати", pl: "Kopiuj")
}
pub fn paste() -> &'static str {
    t!("Вставить", "Paste", ar: "لصق", ja: "貼り付け", pt: "Colar", zh: "粘贴", es: "Pegar", de: "Einfügen", fr: "Coller", tr: "Yapıştır", tw: "貼上", uk: "Вставити", pl: "Wklej")
}
pub fn rename() -> &'static str {
    t!("Переименовать", "Rename", ar: "إعادة تسمية", ja: "名前の変更", pt: "Renomear", zh: "重命名", es: "Cambiar nombre", de: "Umbenennen", fr: "Renommer", tr: "Yeniden adlandır", tw: "重新命名", ko: "이름 바꾸기", uk: "Перейменувати", pl: "Zmień nazwę")
}
pub fn delete() -> &'static str {
    t!("Удалить", "Delete", ar: "حذف", ja: "削除", pt: "Excluir", zh: "删除", es: "Eliminar", de: "Löschen", fr: "Supprimer", tr: "Sil", tw: "刪除", uk: "Видалити", pl: "Usuń")
}
pub fn terminal() -> &'static str {
    t!("Открыть в Терминале", "Open in Terminal", ar: "فتح في Terminal", ja: "ターミナルで開く", pt: "Abrir no Terminal", zh: "在终端中打开", es: "Abrir en Terminal", de: "In Terminal öffnen", fr: "Ouvrir dans le terminal", tr: "Terminal'de aç", tw: "在終端機中開啟", uk: "Відкрити в Терміналі", pl: "Otwórz w Terminalu")
}
pub fn search_in(a: &str) -> String {
    tf!("Поиск в «{}»", "Search in {}", ar: "البحث في {}", ja: "{} 内を検索", pt: "Pesquisar em {}", zh: "在 {} 中搜索", es: "Buscar en {}", de: "In {} suchen", fr: "Rechercher dans {}", tr: "{} içinde ara", tw: "在 {} 中搜尋", ko: "{}에서 검색", uk: "Пошук у «{}»", pl: "Szukaj w {}", a)
}
pub fn selected(a: &str) -> String {
    tf!("выбрано: {}", "{} selected", ar: "تم تحديد {}", ja: "{} 個選択", pt: "{} selecionado(s)", zh: "已选择 {} 项", es: "{} seleccionados", de: "{} ausgewählt", fr: "{} élément(s) sélectionné(s)", tr: "{} seçili", tw: "已選取 {} 個項目", uk: "вибрано: {}", pl: "zaznaczono: {}", a)
}
pub fn quick_access() -> &'static str {
    t!("Быстрый доступ", "Quick access", ar: "الوصول السريع", ja: "クイック アクセス", pt: "Acesso rápido", zh: "快速访问", cs: "Rychlý přístup", es: "Acceso rápido", de: "Schnellzugriff", fr: "Accès rapide", tr: "Hızlı erişim", tw: "快速存取", ko: "빠른 액세스", uk: "Швидкий доступ", pl: "Szybki dostęp")
}
pub fn drives() -> &'static str {
    t!("Диски", "Drives", ar: "محركات الأقراص", ja: "ドライブ", pt: "Unidades", zh: "磁盘分区", cs: "Disky", es: "Unidades", de: "Laufwerke", fr: "Lecteurs", tr: "Sürücüler", tw: "磁碟分區", ko: "드라이브", uk: "Диски", pl: "Dyski")
}
pub fn network() -> &'static str {
    t!("Сеть", "Network", ar: "الشبكة", ja: "ネットワーク", pt: "Rede", zh: "网络", cs: "Síť", es: "Red", de: "Netzwerk", fr: "Réseau", tr: "Ağ", tw: "網路", ko: "네트워크", uk: "Мережа", pl: "Sieć")
}
pub fn network_computers() -> &'static str {
    t!("Компьютеры в сети", "Network computers", ar: "أجهزة الشبكة", ja: "ネットワークのコンピューター", pt: "Computadores da rede", zh: "网络计算机", cs: "Počítače v síti", es: "Equipos de la red", de: "Netzwerkcomputer", fr: "Ordinateurs du réseau", tr: "Ağdaki bilgisayarlar", tw: "網路電腦", ko: "네트워크 컴퓨터", uk: "Комп'ютери в мережі", pl: "Komputery w sieci")
}
pub fn open() -> &'static str {
    t!("Открыть", "Open", ar: "فتح", ja: "開く", pt: "Abrir", zh: "打开", es: "Abrir", de: "Öffnen", fr: "Ouvrir", tr: "Aç", tw: "開啟", ko: "열기", uk: "Відкрити", pl: "Otwórz")
}
pub fn open_tab() -> &'static str {
    t!("Открыть в новой вкладке", "Open in new tab", ar: "فتح في علامة تبويب جديدة", ja: "新しいタブで開く", pt: "Abrir em nova guia", zh: "在新标签页中打开", es: "Abrir en nueva pestaña", de: "In neuem Tab öffnen", fr: "Ouvrir dans un nouvel onglet", tr: "Yeni sekmede aç", tw: "在新分頁中開啟", ko: "새 탭에서 열기", uk: "Відкрити в новій вкладці", pl: "Otwórz w nowej karcie")
}
pub fn copy_path() -> &'static str {
    t!("Копировать как путь", "Copy as path", ar: "نسخ كمسار", pt: "Copiar como caminho", zh: "复制文件地址", es: "Copiar como ruta", de: "Als Pfad kopieren", fr: "Copier en tant que chemin d’accès", tw: "複製為路徑", uk: "Копіювати як шлях", pl: "Kopiuj jako ścieżkę")
}
pub fn properties() -> &'static str {
    t!("Свойства", "Properties", ar: "خصائص", ja: "プロパティ", pt: "Propriedades", zh: "属性", es: "Propiedades", de: "Eigenschaften", fr: "Propriétés", tr: "Özellikler", tw: "內容", uk: "Властивості", pl: "Właściwości")
}
pub fn pin() -> &'static str {
    t!("Закрепить в быстром доступе", "Pin to Quick access", ar: "التثبيت في الوصول السريع", ja: "クイック アクセスにピン留め", pt: "Fixar no Acesso rápido", zh: "固定到快速访问", es: "Anclar a Acceso rápido", de: "An Schnellzugriff anheften", fr: "Épingler à l’accès rapide", tr: "Hızlı erişime sabitle", tw: "釘選到快速存取", uk: "Закріпити у швидкому доступі", pl: "Przypnij do Szybkiego dostępu")
}
pub fn unpin() -> &'static str {
    t!("Открепить от быстрого доступа", "Unpin from Quick access", ar: "إلغاء التثبيت من الوصول السريع", ja: "クイック アクセスからピン留めを解除", pt: "Desafixar do Acesso rápido", zh: "从快速访问取消固定", es: "Desanclar de Acceso rápido", de: "Von Schnellzugriff lösen", fr: "Désépingler de l’accès rapide", tr: "Hızlı erişimden kaldır", tw: "從快速存取取消釘選", uk: "Відкріпити від швидкого доступу", pl: "Odepnij od Szybkiego dostępu")
}
pub fn free_of(a: &str, b: &str) -> String {
    tf!("{} свободно из {}", "{} free of {}", ar: "{} حرة من {}", ja: "{} 空き / {}", pt: "{} livres de {}", zh: "{} 可用，共 {}", es: "{} libres de {}", de: "{} frei von {}", fr: "{} libres sur {}", tr: "{} boş / {}", tw: "可用 {}，共 {}", uk: "{} вільно з {}", pl: "{} wolne z {}", a, b)
}
pub fn new_folder() -> &'static str {
    t!("Новая папка", "New folder", ar: "مجلد جديد", ja: "新しいフォルダー", pt: "Nova pasta", zh: "新建文件夹", es: "Nueva carpeta", de: "Neuer Ordner", fr: "Nouveau dossier", tr: "Yeni klasör", tw: "新增資料夾", ko: "새 폴더", uk: "Нова тека", pl: "Nowy folder")
}
pub fn recent_files() -> &'static str {
    t!("Недавние файлы", "Recent files", ar: "الملفات الأخيرة", ja: "最近使ったファイル", pt: "Arquivos recentes", zh: "最近使用的文件", es: "Archivos recientes", de: "Zuletzt verwendete Dateien", fr: "Fichiers récents", tr: "Son kullanılan dosyalar", tw: "最近使用的檔案", ko: "최근 파일", uk: "Нещодавні файли", pl: "Ostatnie pliki")
}
pub fn release_right() -> &'static str {
    t!("Отпустите, чтобы открыть справа", "Release to open on the right", ar: "أفلت للفتح على اليمين", ja: "離すと右側に開きます", pt: "Solte para abrir à direita", zh: "松开以在右侧打开", es: "Suelta para abrir a la derecha", de: "Loslassen, um rechts zu öffnen", fr: "Relâchez pour ouvrir à droite", tr: "Bırakınca sağda açılır", tw: "放開即可在右側開啟", ko: "놓으면 오른쪽에서 열립니다", uk: "Відпустіть, щоб відкрити праворуч", pl: "Upuść, aby otworzyć po prawej")
}
pub fn release_left() -> &'static str {
    t!("Отпустите, чтобы открыть слева", "Release to open on the left", ar: "أفلت للفتح على اليسار", ja: "離すと左側に開きます", pt: "Solte para abrir à esquerda", zh: "松开以在左侧打开", es: "Suelta para abrir a la izquierda", de: "Loslassen, um links zu öffnen", fr: "Relâchez pour ouvrir à gauche", tr: "Bırakınca solda açılır", tw: "放開即可在左側開啟", ko: "놓으면 왼쪽에서 열립니다", uk: "Відпустіть, щоб відкрити ліворуч", pl: "Upuść, aby otworzyć po lewej")
}
pub fn settings() -> &'static str {
    t!("Параметры", "Settings", ar: "الإعدادات", ja: "設定", pt: "Configurações", zh: "设置", es: "Configuración", de: "Einstellungen", fr: "Paramètres", tr: "Ayarlar", tw: "設定", ko: "설정", uk: "Параметри", pl: "Ustawienia")
}
pub fn here() -> &'static str {
    t!("Эта папка", "This folder", ar: "هذا المجلد", ja: "このフォルダー", pt: "Esta pasta", zh: "当前文件夹", es: "Esta carpeta", de: "Dieser Ordner", fr: "Ce dossier", tr: "Bu klasör", tw: "目前資料夾", ko: "이 폴더", uk: "Ця тека", pl: "Ten folder")
}
pub fn connect() -> &'static str {
    t!("Подключить сетевой диск…", "Map network drive…", ar: "تعيين محرك أقراص الشبكة…", ja: "ネットワーク ドライブの割り当て…", pt: "Mapear unidade de rede…", zh: "映射网络驱动器…", es: "Conectar a unidad de red…", fr: "Connecter un lecteur réseau…", ko: "네트워크 드라이브 연결…", tw: "連線網路磁碟機…", uk: "Підключити мережевий диск…", de: "Netzlaufwerk verbinden…", pl: "Mapuj dysk sieciowy…")
}
pub fn this_drive() -> &'static str {
    t!("Этот диск", "This drive", ar: "محرك الأقراص هذا", ja: "このドライブ", pt: "Esta unidade", zh: "当前驱动器", es: "Esta unidad", de: "Dieses Laufwerk", fr: "Ce lecteur", tr: "Bu sürücü", tw: "目前磁碟機", ko: "이 드라이브", uk: "Цей диск", pl: "Ten dysk")
}
pub fn all_drives() -> &'static str {
    t!("Все диски", "All drives", ar: "كل محركات الأقراص", ja: "全ドライブ", pt: "Todas as unidades", zh: "所有驱动器", es: "Todas las unidades", de: "Alle Laufwerke", fr: "Tous les lecteurs", tr: "Tüm sürücüler", tw: "所有磁碟機", ko: "모든 드라이브", uk: "Усі диски", pl: "Wszystkie dyski")
}
// What the original has no text for.
pub fn close_tab() -> &'static str {
    t!("Закрыть вкладку", "Close tab", ja: "タブを閉じる", pt: "Fechar aba", zh: "关闭标签页", tw: "關閉分頁", uk: "Закрити вкладку", es: "Cerrar pestaña", fr: "Fermer l’onglet", de: "Tab schließen", pl: "Zamknij kartę")
}
pub fn reopen_tab() -> &'static str {
    t!("Открыть закрытую вкладку", "Reopen closed tab", ja: "閉じたタブを開く", pt: "Reabrir aba fechada", zh: "重新打开关闭的标签页", tw: "重新開啟關閉的分頁", uk: "Відкрити закриту вкладку", es: "Reabrir pestaña cerrada", fr: "Rouvrir l’onglet fermé", de: "Geschlossenen Tab öffnen", pl: "Otwórz zamkniętą kartę")
}
pub fn close_others() -> &'static str {
    t!("Закрыть другие вкладки", "Close other tabs", de: "Andere Tabs schließen", es: "Cerrar las demás pestañas", fr: "Fermer les autres onglets", pl: "Zamknij inne karty")
}
pub fn move_window() -> &'static str {
    t!("Перенести в новое окно", "Move to new window", de: "In neues Fenster verschieben", es: "Mover a una ventana nueva", fr: "Déplacer vers une nouvelle fenêtre", pl: "Przenieś do nowego okna")
}
pub fn open_window() -> &'static str {
    t!("Открыть в новом окне", "Open in new window", de: "In neuem Fenster öffnen", es: "Abrir en una ventana nueva", fr: "Ouvrir dans une nouvelle fenêtre", pl: "Otwórz w nowym oknie")
}
pub fn open_side() -> &'static str {
    t!("Открыть рядом", "Open on the other side", de: "Auf der anderen Seite öffnen", es: "Abrir al otro lado", fr: "Ouvrir de l’autre côté", pl: "Otwórz obok")
}
pub fn frequent() -> &'static str {
    t!("Часто открываемые папки", "Frequent folders", de: "Häufige Ordner", es: "Carpetas frecuentes", fr: "Dossiers fréquents", pl: "Częste foldery")
}
pub fn eject() -> &'static str {
    t!("Извлечь", "Eject", de: "Auswerfen", es: "Expulsar", fr: "Éjecter", pl: "Wysuń")
}
pub fn sort() -> &'static str {
    t!("Сортировка", "Sort", ja: "並べ替え", zh: "排序", de: "Sortieren", es: "Ordenar", fr: "Trier", pl: "Sortuj")
}
pub fn no_folder(p: &str) -> String {
    tf!("Не найдено: {}", "{} was not found", de: "{} wurde nicht gefunden", es: "No se encontró {}", fr: "{} est introuvable", pl: "Nie znaleziono: {}", p)
}
pub fn not_opened(what: &str, why: &str) -> String {
    tf!("Не удалось открыть {}. {}", "{} could not be opened. {}", de: "{} ließ sich nicht öffnen. {}", es: "No se pudo abrir {}. {}", fr: "Impossible d’ouvrir {}. {}", pl: "Nie można otworzyć {}. {}", what, why)
}
/// What a job could not do. Without a name it is about the job itself, such as an undo that is not possible.
pub fn failed(p: &std::path::Path, why: &str) -> String {
    match p.file_name() {
        Some(name) => format!("{}: {why}", name.to_string_lossy()),
        None => why.into(),
    }
}
pub fn files() -> &'static str {
    t!("Файлы", "Files", ja: "ファイル", pt: "Arquivos", zh: "文件", tw: "檔案", ko: "파일", uk: "Файли", es: "Archivos", de: "Dateien", fr: "Fichiers", tr: "Dosyalar", pl: "Pliki", it: "File")
}
pub fn text_file() -> &'static str {
    t!("Текстовый документ.txt", "Text file.txt", de: "Textdatei.txt", es: "Archivo de texto.txt", fr: "Fichier texte.txt", pl: "Plik tekstowy.txt")
}
pub fn password() -> &'static str {
    t!("Пароль", "Password", de: "Passwort", es: "Contraseña", fr: "Mot de passe", pl: "Hasło")
}
pub fn wrong_password() -> &'static str {
    t!("Пароль не подошёл", "That password is not right", de: "Das Passwort ist falsch", es: "La contraseña no es correcta", fr: "Ce mot de passe est faux", pl: "To hasło jest złe")
}
pub fn ok() -> &'static str {
    t!("ОК", "OK")
}
pub fn extract_to() -> &'static str {
    t!("Куда извлечь", "Extract to", de: "Entpacken nach", es: "Extraer en", fr: "Extraire vers", pl: "Wyodrębnij do")
}
pub fn kind() -> &'static str {
    t!("Тип", "Type", de: "Typ", es: "Tipo", fr: "Type", pl: "Typ", ja: "種類", pt: "Tipo", zh: "类型", uk: "Тип")
}
pub fn size() -> &'static str {
    t!("Размер", "Size", de: "Größe", es: "Tamaño", fr: "Taille", pl: "Rozmiar", ja: "サイズ", pt: "Tamanho", zh: "大小", uk: "Розмір")
}
pub fn location() -> &'static str {
    t!("Расположение", "Location", de: "Ort", es: "Ubicación", fr: "Emplacement", pl: "Lokalizacja", ja: "場所", pt: "Local", zh: "位置", uk: "Розташування")
}
pub fn modified() -> &'static str {
    t!("Изменён", "Date modified", de: "Geändert", es: "Modificado", fr: "Modifié le", pl: "Zmodyfikowano", ja: "更新日時", pt: "Modificado", zh: "修改日期", uk: "Змінено")
}
pub fn open_location() -> &'static str {
    t!("Открыть расположение файла", "Open file location", de: "Dateispeicherort öffnen", es: "Abrir ubicación del archivo", fr: "Ouvrir l’emplacement du fichier", pl: "Otwórz lokalizację pliku")
}
pub fn connect_to() -> &'static str {
    t!("Адрес сервера", "Address of the server", de: "Adresse des Servers", es: "Dirección del servidor", fr: "Adresse du serveur", pl: "Adres serwera")
}
pub fn not_mounted() -> &'static str {
    t!("Не подключён", "Not connected", de: "Nicht verbunden", es: "No conectado", fr: "Non connecté", pl: "Niepodłączony")
}
/// "3 items" with the right plural.
pub fn items(k: usize) -> String {
    let slavic = |one: &str, few: &str, many: &str| match (k % 10, k % 100) {
        (1, x) if x != 11 => format!("{k} {one}"),
        (2..=4, x) if !(12..=14).contains(&x) => format!("{k} {few}"),
        _ => format!("{k} {many}"),
    };
    let plural = |one: &str, more: &str| format!("{k} {}", if k == 1 { one } else { more });
    match smooth_kit::lang() {
        Lang::Ru => slavic("объект", "объекта", "объектов"),
        Lang::Uk => slavic("об'єкт", "об'єкти", "об'єктів"),
        Lang::Pl if k == 1 => "1 element".into(),
        Lang::Pl => slavic("elementów", "elementy", "elementów"),
        Lang::Ja => format!("{k} 個の項目"),
        Lang::Zh => format!("{k} 个项目"),
        Lang::ZhTw => format!("{k} 個項目"),
        Lang::Ko => format!("{k}개 항목"),
        Lang::Tr => format!("{k} öğe"),
        Lang::Pt => plural("item", "itens"),
        Lang::Fr => plural("élément", "éléments"),
        Lang::De => plural("Element", "Elemente"),
        Lang::Es => plural("elemento", "elementos"),
        _ => plural("item", "items"),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn one_item_is_not_items() {
        assert_eq!((super::items(1), super::items(0), super::items(21)), ("1 item".into(), "0 items".into(), "21 items".into()));
    }
    #[test]
    fn a_failed_undo_does_not_speak_of_a_file_without_a_name() {
        assert_eq!(super::failed("".as_ref(), "This action can't be undone"), "This action can't be undone");
        assert_eq!(super::failed("/home/user/a.txt".as_ref(), "No space left"), "a.txt: No space left");
    }
}
