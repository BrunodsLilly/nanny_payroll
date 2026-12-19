//! The document model: headings, facts, lines of money, grids and paragraphs. Every value is
//! already text (money, hours and dates through their `Display`), so every renderer shows the
//! same figures and wording.

/// What a document is; renderers may lay each kind out differently.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One week's pay statement.
    Statement,
    /// A year by quarter, with W-2 figures.
    Year,
    /// Every pay statement of a year, one after another.
    Statements,
    /// A year-end tax form: the W-2 employee copies or the W-2 and W-3 entry sheet.
    TaxForm,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document {
    /// For a file's title and metadata. Never holds a person's name.
    pub title: String,
    pub kind: Kind,
    pub blocks: Vec<Block>,
}

/// A piece of text: runs, some of them bold.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Text(pub Vec<Run>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub bold: bool,
}

impl Text {
    pub fn plain(text: impl Into<String>) -> Text {
        Text(vec![Run {
            text: text.into(),
            bold: false,
        }])
    }

    /// Add a run, plain.
    pub fn then(mut self, text: impl Into<String>) -> Text {
        self.0.push(Run {
            text: text.into(),
            bold: false,
        });
        self
    }

    /// Add a run, bold.
    pub fn bold(mut self, text: impl Into<String>) -> Text {
        self.0.push(Run {
            text: text.into(),
            bold: true,
        });
        self
    }

    /// All runs joined, without styling.
    pub fn to_plain(&self) -> String {
        self.0.iter().map(|r| r.text.as_str()).collect()
    }
}

impl From<&str> for Text {
    fn from(s: &str) -> Text {
        Text::plain(s)
    }
}

impl From<String> for Text {
    fn from(s: String) -> Text {
        Text::plain(s)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    /// `level` is 2 or 3.
    Heading {
        level: u8,
        text: String,
    },
    /// Label and value pairs (employer, pay date, rate).
    Facts(Vec<(String, Text)>),
    /// Labelled amounts, one column of money (a pay slip).
    Lines(Vec<Line>),
    /// A table with a header row.
    Grid(Grid),
    Paragraph {
        text: Text,
        styles: Styles,
    },
    /// Start a new page where pages exist.
    PageBreak,
    /// A part the driver fills (buttons, links); renderers without one show nothing.
    Slot(Slot),
}

/// Driver-specific parts the document marks but does not own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// The statement page's buttons, first in the statement.
    StatementActions,
    /// The year page's links to other years, under the heading.
    YearLinks,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineKind {
    #[default]
    Normal,
    /// A subtotal or total, set apart.
    Total,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub label: String,
    /// A small note under or beside the label; empty for none.
    pub note: String,
    pub amount: String,
    pub kind: LineKind,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Left,
    Right,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub text: String,
    pub align: Align,
}

impl Cell {
    pub fn left(text: impl Into<String>) -> Cell {
        Cell {
            text: text.into(),
            align: Align::Left,
        }
    }

    pub fn right(text: impl Into<String>) -> Cell {
        Cell {
            text: text.into(),
            align: Align::Right,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridRow {
    pub cells: Vec<Cell>,
    pub kind: LineKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grid {
    /// The header row; a cell may be empty.
    pub columns: Vec<Cell>,
    pub rows: Vec<GridRow>,
    /// The last column of normal rows is emphasized (the year total); total rows are not.
    pub emphasize_last_column: bool,
    /// Wide: may scroll sideways on a narrow screen.
    pub scroll: bool,
}

/// A paragraph's styles; any combination.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Styles {
    pub muted: bool,
    pub small: bool,
    pub warning: bool,
}

impl Styles {
    pub const PLAIN: Styles = Styles {
        muted: false,
        small: false,
        warning: false,
    };
    pub const MUTED: Styles = Styles {
        muted: true,
        small: false,
        warning: false,
    };
    pub const MUTED_SMALL: Styles = Styles {
        muted: true,
        small: true,
        warning: false,
    };
}
