//! Ending, stopping and ranking processes. `started` is that of the `Proc`: a number that belongs to another process by now is left alone.
use super::Result;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    /// Asks it to end.
    End,
    Kill,
    Stop,
    Go,
    /// Files and settings are to be read again.
    Reload,
}
/// Asks for a password through polkit if `admin`.
pub fn signal(_pid: u32, _started: i64, _s: Signal, _admin: bool) -> Result<()> {
    Ok(())
}
/// Names of ranks with the `nice` they mean, the highest first.
pub fn ranks() -> [(&'static str, i32); 6] {
    use smooth_kit::t;
    [
        (t!("Реального времени", "Realtime", de: "Echtzeit", es: "Tiempo real", fr: "Temps réel", pl: "Czasu rzeczywistego", ja: "リアルタイム", zh: "实时"), -20),
        (t!("Высокий", "High", de: "Hoch", es: "Alta", fr: "Haute", pl: "Wysoki", ja: "高", zh: "高"), -10),
        (t!("Выше среднего", "Above normal", de: "Höher als normal", es: "Por encima de lo normal", fr: "Supérieure à la normale", pl: "Powyżej normalnego", ja: "通常以上", zh: "高于正常"), -5),
        (t!("Обычный", "Normal", de: "Normal", es: "Normal", fr: "Normale", pl: "Normalny", ja: "通常", zh: "正常"), 0),
        (t!("Ниже среднего", "Below normal", de: "Niedriger als normal", es: "Por debajo de lo normal", fr: "Inférieure à la normale", pl: "Poniżej normalnego", ja: "通常以下", zh: "低于正常"), 5),
        (t!("Низкий", "Low", de: "Niedrig", es: "Baja", fr: "Basse", pl: "Niski", ja: "低", zh: "低"), 19),
    ]
}
pub fn set_nice(_pid: u32, _started: i64, _nice: i32, _admin: bool) -> Result<()> {
    Ok(())
}
/// The cores it may run on.
pub fn cores(_pid: u32) -> Vec<usize> {
    vec![]
}
pub fn set_cores(_pid: u32, _started: i64, _cores: &[usize]) -> Result<()> {
    Ok(())
}
/// Runs a command as from a terminal, or opens what it names.
pub fn run(_command: &str, _admin: bool) -> Result<()> {
    Ok(())
}
