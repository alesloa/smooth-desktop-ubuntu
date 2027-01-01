//! What files say about themselves. Programs that know more are asked if they are there; without them there is a line less.
use crate::thumbs::{make, outside, pic};
use crate::{Cancel, Entry};
use smooth_kit::{fmt, glib, t};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

/// What music says about itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tags {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub year: Option<u32>,
    pub track: Option<u32>,
    pub secs: u64,
    /// In kbit/s.
    pub rate: Option<u32>,
    /// How many times in a second it is measured.
    pub samples: Option<u32>,
    pub channels: Option<u8>,
}
/// On a thread. `None` if it is no music, or broken.
pub fn tags(path: &Path) -> Option<Tags> {
    use lofty::file::{AudioFile, TaggedFileExt};
    use lofty::tag::Accessor;
    let read = || {
        let file = make::sound(path, lofty::config::ParseOptions::new().read_cover_art(false))?;
        let p = file.properties();
        let mut t = Tags { secs: p.duration().as_secs(), rate: p.audio_bitrate().or(p.overall_bitrate()), samples: p.sample_rate(), channels: p.channels(), ..Tags::default() };
        // The first tag that says something about it.
        for tag in file.primary_tag().into_iter().chain(file.tags()) {
            for (to, from) in [(&mut t.title, tag.title()), (&mut t.artist, tag.artist()), (&mut t.album, tag.album()), (&mut t.genre, tag.genre())] {
                if to.is_empty() {
                    *to = from.unwrap_or_default().trim().to_string();
                }
            }
            t.year = t.year.or(tag.date().map(|d| d.year as u32).filter(|y| *y > 0));
            t.track = t.track.or(tag.track()).filter(|n| *n > 0);
        }
        Some(t)
    };
    std::panic::catch_unwind(read).ok().flatten()
}

type Facts = Vec<(String, String)>;
struct List(Facts);
impl List {
    fn add(&mut self, name: &str, value: impl Into<String>) {
        let value: String = value.into();
        let value = value.trim();
        if !value.is_empty() && !self.0.iter().any(|f| f.0 == name) {
            self.0.push((name.into(), value.into()));
        }
    }
    fn size(&mut self, (w, h): (u32, u32)) {
        if w > 0 && h > 0 {
            self.add(t!("Разрешение", "Resolution", ar: "الدقة", ja: "解像度", pt: "Resolução", zh: "分辨率", es: "Resolución", de: "Auflösung", fr: "Résolution", tr: "Çözünürlük", tw: "解析度", ko: "해상도", uk: "Роздільна здатність", pl: "Rozdzielczość"), format!("{w} × {h}"));
        }
    }
    fn length(&mut self, secs: u64) {
        if secs > 0 {
            self.add(t!("Длительность", "Length", de: "Länge", es: "Duración", fr: "Durée", pl: "Długość", pt: "Duração", it: "Durata", uk: "Тривалість", tr: "Süre", ja: "長さ", zh: "时长", tw: "長度", ko: "길이", ar: "المدة"), fmt::clock(secs));
        }
    }
    fn rate(&mut self, kbit: u32) {
        if kbit > 0 {
            self.add(t!("Битрейт", "Bit rate", de: "Bitrate", es: "Tasa de bits", fr: "Débit", pl: "Szybkość transmisji", pt: "Taxa de bits", it: "Bitrate", uk: "Бітрейт", tr: "Bit hızı", ja: "ビットレート", zh: "比特率", tw: "位元速率", ko: "비트 전송률", ar: "معدل البت"), format!("{kbit} kbit/s"));
        }
    }
    fn title(&mut self, s: impl Into<String>) {
        self.add(t!("Название", "Title", de: "Titel", es: "Título", fr: "Titre", pl: "Tytuł", pt: "Título", it: "Titolo", uk: "Назва", tr: "Başlık", ja: "タイトル", zh: "标题", tw: "標題", ko: "제목", ar: "العنوان"), s);
    }
    fn author(&mut self, s: impl Into<String>) {
        self.add(t!("Автор", "Author", de: "Autor", es: "Autor", fr: "Auteur", pl: "Autor", pt: "Autor", it: "Autore", uk: "Автор", tr: "Yazar", ja: "作成者", zh: "作者", tw: "作者", ko: "만든 이", ar: "المؤلف"), s);
    }
    fn pages(&mut self, s: impl Into<String>) {
        self.add(t!("Страницы", "Pages", de: "Seiten", es: "Páginas", fr: "Pages", pl: "Strony", pt: "Páginas", it: "Pagine", uk: "Сторінки", tr: "Sayfa", ja: "ページ数", zh: "页数", tw: "頁數", ko: "페이지", ar: "الصفحات"), s);
    }
}
/// Name and value, such as `Resolution` and `4000 × 3000`. On a thread.
pub fn about(e: &Entry) -> Facts {
    let mut l = List(vec![]);
    if let Some(to) = &e.link {
        l.add(t!("Ссылка на", "Link to", de: "Verknüpft mit", es: "Enlace a", fr: "Lien vers", pl: "Dowiązanie do", pt: "Link para", it: "Collegamento a", uk: "Посилання на", tr: "Bağlantı", ja: "リンク先", zh: "链接到", tw: "連結到", ko: "연결 대상", ar: "رابط إلى"), to.to_string_lossy());
    }
    if e.folder || e.broken || e.inside.is_some() || e.size == 0 {
        return l.0;
    }
    let (path, stop) = (&e.path, Cancel::default());
    match &*e.mime {
        m if m.starts_with("image/") || make::is_psd(m) => picture(path, m, &mut l),
        m if m.starts_with("audio/") => music(path, &mut l),
        m if m.starts_with("video/") => video(path, &mut l, &stop),
        "application/pdf" => pdf(path, &mut l, &stop),
        m if make::is_font(m) => font(path, &mut l, &stop),
        m if make::is_document(m) => document(path, &mut l),
        _ => {}
    }
    l.0
}

fn picture(path: &Path, mime: &str, l: &mut List) {
    use exif::{In, Tag, Value};
    let exif = pic::exif(path);
    let number = |t: Tag| exif.as_ref()?.get_field(t, In::PRIMARY)?.value.get_uint(0);
    let inside = || Some((number(Tag::PixelXDimension)?, number(Tag::PixelYDimension)?));
    if let Some(size) = make::size(path, mime).or_else(inside) {
        l.size(size);
    }
    let Some(exif) = &exif else { return };
    let text = |t: Tag| match &exif.get_field(t, In::PRIMARY)?.value {
        Value::Ascii(v) => Some(String::from_utf8_lossy(v.first()?).trim_matches(['\0', ' ']).to_string()).filter(|s| !s.is_empty()),
        _ => None,
    };
    let fraction = |t: Tag| match &exif.get_field(t, In::PRIMARY)?.value {
        Value::Rational(v) => v.first().filter(|r| r.denom != 0 && r.num != 0).map(|r| r.to_f64()),
        _ => None,
    };
    if let Some(d) = text(Tag::DateTimeOriginal).or_else(|| text(Tag::DateTime)).and_then(|d| taken(&d)) {
        l.add(t!("Снято", "Date taken", de: "Aufgenommen", es: "Fecha de captura", fr: "Prise de vue", pl: "Data wykonania", pt: "Data da foto", it: "Data di scatto", uk: "Знято", tr: "Çekildiği tarih", ja: "撮影日時", zh: "拍摄日期", tw: "拍攝日期", ko: "찍은 날짜", ar: "تاريخ الالتقاط"), d);
    }
    let (make, model) = (text(Tag::Make).unwrap_or_default(), text(Tag::Model).unwrap_or_default());
    // Most models begin with the name of who made them.
    let first = make.split_whitespace().next().unwrap_or_default().to_lowercase();
    let camera = if model.to_lowercase().starts_with(&first) { model } else { format!("{make} {model}") };
    l.add(t!("Камера", "Camera", de: "Kamera", es: "Cámara", fr: "Appareil photo", pl: "Aparat", pt: "Câmera", it: "Fotocamera", uk: "Камера", tr: "Kamera", ja: "カメラ", zh: "相机", tw: "相機", ko: "카메라", ar: "الكاميرا"), camera);
    let time = fraction(Tag::ExposureTime).map(|s| if s < 0.5 { format!("1/{} s", (1.0 / s).round()) } else { format!("{} s", short(s)) });
    let all = [
        fraction(Tag::FNumber).map(|f| format!("f/{}", short(f))),
        time,
        number(Tag::PhotographicSensitivity).map(|i| format!("ISO {i}")),
        fraction(Tag::FocalLength).map(|f| format!("{} mm", short(f))),
    ];
    l.add(t!("Экспозиция", "Exposure", de: "Belichtung", es: "Exposición", fr: "Exposition", pl: "Ekspozycja", pt: "Exposição", it: "Esposizione", uk: "Експозиція", tr: "Pozlama", ja: "露出", zh: "曝光", tw: "曝光", ko: "노출", ar: "التعريض"), all.into_iter().flatten().collect::<Vec<_>>().join("  "));
}
fn short(v: f64) -> String {
    fmt::number(v, if (v - v.round()).abs() < 0.05 { 0 } else { 1 })
}
/// `2026:05:17 14:05:09`, without a zone: it is the time of the clock in the camera.
fn taken(s: &str) -> Option<String> {
    let n: Vec<i32> = s.split([':', ' ']).filter_map(|n| n.parse().ok()).collect();
    let [y, m, d, h, min, ..] = n[..] else { return None };
    glib::DateTime::from_local(y, m, d, h, min, 0.0).ok().map(|d| fmt::date(d.to_unix()))
}
fn music(path: &Path, l: &mut List) {
    let Some(t) = tags(path) else { return };
    l.title(t.title);
    l.add(t!("Исполнитель", "Artist", de: "Interpret", es: "Artista", fr: "Artiste", pl: "Wykonawca", pt: "Artista", it: "Artista", uk: "Виконавець", tr: "Sanatçı", ja: "アーティスト", zh: "艺术家", tw: "演出者", ko: "음악가", ar: "الفنان"), t.artist);
    l.add(t!("Альбом", "Album", de: "Album", es: "Álbum", fr: "Album", pl: "Album", pt: "Álbum", it: "Album", uk: "Альбом", tr: "Albüm", ja: "アルバム", zh: "专辑", tw: "專輯", ko: "앨범", ar: "الألبوم"), t.album);
    l.add(
        t!("Жанр", "Genre", de: "Genre", es: "Género", fr: "Genre", pl: "Gatunek", pt: "Gênero", it: "Genere", uk: "Жанр", tr: "Tür", ja: "ジャンル", zh: "流派", tw: "類型", ko: "장르", ar: "النوع"),
        t.genre,
    );
    l.add(
        t!("Год", "Year", de: "Jahr", es: "Año", fr: "Année", pl: "Rok", pt: "Ano", it: "Anno", uk: "Рік", tr: "Yıl", ja: "年", zh: "年份", tw: "年份", ko: "연도", ar: "السنة"),
        t.year.map(|y| y.to_string()).unwrap_or_default(),
    );
    l.length(t.secs);
    l.rate(t.rate.unwrap_or(0));
}

fn video(path: &Path, l: &mut List, stop: &Cancel) {
    let v = if outside::able("ffprobe") {
        ffprobe(path, stop)
    } else if outside::able("gst-discoverer-1.0") {
        discoverer(path, stop)
    } else {
        None
    };
    let Some(v) = v else { return l.length(tags(path).map_or(0, |t| t.secs)) };
    l.length(v.secs.round() as u64);
    l.size(v.size);
    if v.frames > 0.0 {
        l.add(t!("Частота кадров", "Frame rate", de: "Bildrate", es: "Velocidad de fotogramas", fr: "Images par seconde", pl: "Liczba klatek", pt: "Taxa de quadros", it: "Frequenza fotogrammi", uk: "Частота кадрів", tr: "Kare hızı", ja: "フレームレート", zh: "帧率", tw: "畫面播放速率", ko: "프레임 속도", ar: "معدل الإطارات"), format!("{} fps", fmt::number(v.frames, if (v.frames - v.frames.round()).abs() < 0.005 { 0 } else { 2 })));
    }
    l.add(t!("Кодеки", "Codecs", de: "Codecs", es: "Códecs", fr: "Codecs", pl: "Kodeki", pt: "Codecs", it: "Codec", uk: "Кодеки", tr: "Kodekler", ja: "コーデック", zh: "编解码器", tw: "轉碼器", ko: "코덱", ar: "برامج الترميز"), v.codecs.join(", "));
    l.rate(v.rate);
}
#[derive(Default, Debug, PartialEq)]
struct Video {
    secs: f64,
    size: (u32, u32),
    frames: f64,
    codecs: Vec<String>,
    rate: u32,
}
fn ratio(s: &str) -> f64 {
    let (a, b) = s.split_once('/').unwrap_or((s, "1"));
    a.parse::<f64>().ok().zip(b.parse::<f64>().ok()).filter(|r| r.1 > 0.0).map_or(0.0, |r| r.0 / r.1)
}
fn ffprobe(path: &Path, stop: &Cancel) -> Option<Video> {
    let fields = "format=duration,bit_rate:stream=codec_type,codec_name,width,height,avg_frame_rate:stream_side_data=rotation:stream_disposition=attached_pic";
    let args = ["-v", "error", "-of", "flat", "-show_entries", fields].map(OsStr::new);
    let args: Vec<&OsStr> = args.into_iter().chain([OsStr::new("-i"), path.as_os_str()]).collect();
    Some(flat(&String::from_utf8_lossy(&outside::about(path, "ffprobe", &args, 1 << 20, stop)?)))
}
/// Lines such as `streams.stream.0.codec_name="h264"`.
fn flat(text: &str) -> Video {
    let all: std::collections::HashMap<&str, &str> = text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k, v.trim_matches('"'))).collect();
    let mut v = Video {
        secs: all.get("format.duration").and_then(|s| s.parse().ok()).unwrap_or(0.0),
        rate: all.get("format.bit_rate").and_then(|s| s.parse::<u64>().ok()).map_or(0, |r| (r / 1000) as u32),
        ..Video::default()
    };
    for i in 0.. {
        let get = |k: &str| all.get(format!("streams.stream.{i}.{k}").as_str()).copied();
        let Some(kind) = get("codec_type") else { break };
        // The cover of a film is a stream as well.
        if !matches!(kind, "video" | "audio") || get("disposition.attached_pic") == Some("1") {
            continue;
        }
        if kind == "video" && v.size == (0, 0) {
            let n = |k| get(k).and_then(|n| n.parse().ok()).unwrap_or(0);
            v.size = (n("width"), n("height"));
            v.frames = get("avg_frame_rate").map_or(0.0, ratio);
            let turned = get("side_data_list.side_data.0.rotation").and_then(|r| r.parse::<i32>().ok()).unwrap_or(0);
            if turned.rem_euclid(180) == 90 {
                v.size = (v.size.1, v.size.0);
            }
        }
        let name = get("codec_name").map(codec).unwrap_or_default();
        if !name.is_empty() && !v.codecs.contains(&name) {
            v.codecs.push(name);
        }
    }
    v
}
/// As people write it.
fn codec(name: &str) -> String {
    match name {
        "h264" => "H.264".into(),
        "hevc" => "H.265".into(),
        "mpeg4" => "MPEG-4".into(),
        "mpeg2video" => "MPEG-2".into(),
        "vorbis" => "Vorbis".into(),
        "opus" => "Opus".into(),
        "unknown" => String::new(),
        n if n.starts_with("pcm") => "PCM".into(),
        n => n.to_uppercase(),
    }
}
fn discoverer(path: &Path, stop: &Cancel) -> Option<Video> {
    // Its words are not translated, but their order is the same in all languages.
    let out = outside::about(path, "gst-discoverer-1.0", &[path.as_os_str()], 1 << 20, stop)?;
    Some(discovered(&String::from_utf8_lossy(&out)))
}
fn discovered(text: &str) -> Video {
    let mut v = Video::default();
    for line in text.lines() {
        let Some((k, value)) = line.trim().split_once(": ") else { continue };
        let value = value.trim();
        match k {
            "Duration" => v.secs = value.split(':').filter_map(|n| n.parse::<f64>().ok()).fold(0.0, |a, n| a * 60.0 + n),
            "Width" if v.size.0 == 0 => v.size.0 = value.parse().unwrap_or(0),
            "Height" if v.size.1 == 0 => v.size.1 = value.parse().unwrap_or(0),
            "Frame rate" if v.frames == 0.0 => v.frames = ratio(value),
            k if k.starts_with("video #") || k.starts_with("audio #") => v.codecs.push(value.split(" (").next().unwrap_or(value).into()),
            _ => {}
        }
    }
    v
}

fn pdf(path: &Path, l: &mut List, stop: &Cancel) {
    let Some(out) = outside::about(path, "pdfinfo", &[path.as_os_str()], 1 << 20, stop) else { return };
    let out = String::from_utf8_lossy(&out);
    let get = |k: &str| out.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix(':')).unwrap_or_default().trim().to_string();
    l.title(get("Title"));
    l.author(get("Author"));
    l.pages(get("Pages"));
    // `612 x 792 pts (letter)`, in points of 1/72 inch.
    let size = get("Page size");
    let n: Vec<f64> = size.split_whitespace().filter_map(|n| n.parse().ok()).collect();
    if let [w, h] = n[..] {
        let mm = |v: f64| (v / 72.0 * 25.4).round();
        let name = size.split(['(', ')']).nth(1).map(|n| format!(" ({n})")).unwrap_or_default();
        l.add(t!("Размер страницы", "Page size", de: "Seitengröße", es: "Tamaño de página", fr: "Format de page", pl: "Rozmiar strony", pt: "Tamanho da página", it: "Dimensioni pagina", uk: "Розмір сторінки", tr: "Sayfa boyutu", ja: "ページサイズ", zh: "页面大小", tw: "頁面大小", ko: "페이지 크기", ar: "حجم الصفحة"), format!("{} × {} mm{name}", mm(w), mm(h)));
    }
}
fn font(path: &Path, l: &mut List, stop: &Cancel) {
    let Some(out) = outside::about(path, "fc-query", &["-f", "%{family[0]}\t%{style[0]}\n"].map(OsStr::new).into_iter().chain([path.as_os_str()]).collect::<Vec<_>>(), 1 << 20, stop) else { return };
    let out = String::from_utf8_lossy(&out).into_owned();
    let all: Vec<(&str, &str)> = out.lines().filter_map(|l| l.split_once('\t')).collect();
    let Some(first) = all.first() else { return };
    l.add(t!("Шрифт", "Font", de: "Schriftart", es: "Fuente", fr: "Police", pl: "Czcionka", pt: "Fonte", it: "Carattere", uk: "Шрифт", tr: "Yazı tipi", ja: "フォント", zh: "字体", tw: "字型", ko: "글꼴", ar: "الخط"), first.0);
    let mut styles: Vec<&str> = all.iter().map(|f| f.1).collect();
    styles.dedup();
    l.add(t!("Начертание", "Style", de: "Schnitt", es: "Estilo", fr: "Style", pl: "Styl", pt: "Estilo", it: "Stile", uk: "Накреслення", tr: "Stil", ja: "スタイル", zh: "样式", tw: "樣式", ko: "스타일", ar: "النمط"), styles.into_iter().take(6).collect::<Vec<_>>().join(", "));
}
/// Office programs and books keep it in small files of XML.
fn document(path: &Path, l: &mut List) {
    let Some(mut zip) = File::open(path).ok().and_then(|f| zip::ZipArchive::new(BufReader::new(f)).ok()) else { return };
    let package: Vec<String> = (0..zip.len()).filter_map(|i| Some(zip.by_index_raw(i).ok()?.name().ok()?.to_string())).filter(|n| n.ends_with(".opf")).take(1).collect();
    for name in ["docProps/core.xml", "docProps/app.xml", "meta.xml"].into_iter().map(String::from).chain(package) {
        let mut xml = String::new();
        if zip.by_name(&name).ok().and_then(|f| f.take(1 << 20).read_to_string(&mut xml).ok()).is_none() {
            continue;
        }
        l.title(inside(&xml, "dc:title"));
        let author = inside(&xml, "dc:creator");
        l.author(if author.is_empty() { inside(&xml, "meta:initial-creator") } else { author });
        l.pages(inside(&xml, "Pages"));
        l.add(t!("Слайды", "Slides", de: "Folien", es: "Diapositivas", fr: "Diapositives", pl: "Slajdy", pt: "Slides", it: "Diapositive", uk: "Слайди", tr: "Slaytlar", ja: "スライド", zh: "幻灯片", tw: "投影片", ko: "슬라이드", ar: "الشرائح"), inside(&xml, "Slides"));
        let count = |k: &str| xml.split_once(&format!("meta:{k}-count=\"")).and_then(|x| x.1.split('"').next()).unwrap_or_default();
        l.pages(count("page"));
        let words = inside(&xml, "Words");
        l.add(t!("Слова", "Words", de: "Wörter", es: "Palabras", fr: "Mots", pl: "Słowa", pt: "Palavras", it: "Parole", uk: "Слова", tr: "Sözcük", ja: "単語数", zh: "字数", tw: "字數", ko: "단어", ar: "الكلمات"), if words.is_empty() { count("word").to_string() } else { words });
    }
}
/// The text of the first tag of this name.
fn inside(xml: &str, tag: &str) -> String {
    let text = xml.match_indices(&format!("<{tag}")).find_map(|(i, t)| {
        let rest = &xml[i + t.len()..];
        rest.starts_with(['>', ' ', '\n']).then(|| rest.split_once('>')?.1.split("</").next())?
    });
    let mut text = text.unwrap_or_default().trim().to_string();
    for (a, b) in [("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&apos;", "'"), ("&amp;", "&")] {
        text = text.replace(a, b);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn music_with_a_hole_is_given_up_soon() {
        let at = std::env::temp_dir().join(format!("smooth-hole-{}.mp3", std::process::id()));
        std::fs::write(&at, b"ID3\x04\0\0\0\0\0\x0aTIT2").unwrap();
        std::fs::File::options().write(true).open(&at).unwrap().set_len(50 << 30).unwrap();
        let begin = std::time::Instant::now();
        assert!(tags(&at).is_none());
        std::fs::remove_file(&at).unwrap();
        assert!(begin.elapsed().as_secs() < 20, "{:?}", begin.elapsed());
    }
    #[test]
    fn films() {
        let v = flat("streams.stream.0.codec_name=\"h264\"\nstreams.stream.0.codec_type=\"video\"\nstreams.stream.0.width=1920\nstreams.stream.0.height=1080\nstreams.stream.0.avg_frame_rate=\"30000/1001\"\nstreams.stream.0.disposition.attached_pic=0\nstreams.stream.0.side_data_list.side_data.0.rotation=-90\nstreams.stream.1.codec_name=\"aac\"\nstreams.stream.1.codec_type=\"audio\"\nstreams.stream.2.codec_name=\"mjpeg\"\nstreams.stream.2.codec_type=\"video\"\nstreams.stream.2.disposition.attached_pic=1\nformat.duration=\"12.500000\"\nformat.bit_rate=\"8000999\"\n");
        assert_eq!((v.size, v.secs, v.rate, v.codecs), ((1080, 1920), 12.5, 8000, vec!["H.264".to_string(), "AAC".into()]));
        assert!((v.frames - 29.97).abs() < 0.01);
        let v = discovered("Properties:\n  Duration: 0:01:03.500000000\n    video #1: H.264 (High Profile)\n      Width: 1280\n      Height: 720\n      Frame rate: 25/1\n    audio #2: MPEG-4 AAC\n");
        assert_eq!(v, Video { secs: 63.5, size: (1280, 720), frames: 25.0, codecs: vec!["H.264".into(), "MPEG-4 AAC".into()], rate: 0 });
    }
    #[test]
    fn what_documents_say() {
        assert_eq!(inside("<a><dc:titles>no</dc:titles><dc:title xml:lang=\"en\"> Tom &amp; Jerry </dc:title></a>", "dc:title"), "Tom & Jerry");
        assert_eq!(inside("<a/>", "dc:title"), "");
    }
    #[test]
    fn when_a_photo_was_taken() {
        assert!(taken("2026:05:17 14:05:09").unwrap().contains("14:05"));
        assert_eq!((taken("    :  :     :  :  "), taken("0000:00:00 00:00:00"), taken("")), (None, None, None));
    }
}
