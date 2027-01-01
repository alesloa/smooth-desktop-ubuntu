//! Pages, columns and rows, made of the data. Knows no widgets, so that all of it can be tested.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Page {
    #[default]
    Processes,
    Performance,
    History,
    Startup,
    Users,
    Details,
    Services,
    Rules,
    Boost,
    Settings,
}
