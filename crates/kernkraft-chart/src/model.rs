// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What a chart part says, read and ready to lay out.

use kernkraft_drawing::{Colour, Fill, Line};

/// The fill and line of a `spPr`; `None` is left to the chart's look.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Format {
    pub fill: Option<Fill>,
    pub line: Option<Line>,
}

/// The run properties of a `txPr` or rich text.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextLook {
    /// Points.
    pub size: Option<f64>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub colour: Option<Colour>,
    pub typeface: Option<String>,
    /// Degrees clockwise, where the text is turned.
    pub rotation: Option<f64>,
}

impl TextLook {
    /// This look, with what it leaves unsaid taken from `base`.
    pub fn over(&self, base: &TextLook) -> TextLook {
        TextLook {
            size: self.size.or(base.size),
            bold: self.bold.or(base.bold),
            italic: self.italic.or(base.italic),
            colour: self.colour.clone().or_else(|| base.colour.clone()),
            typeface: self.typeface.clone().or_else(|| base.typeface.clone()),
            rotation: self.rotation.or(base.rotation),
        }
    }
}

/// A place a title, the legend or the plot area is put by hand, in shares of
/// the chart (21.2.2.104).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Manual {
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub width: Option<f64>,
    pub height: Option<f64>,
    /// Whether the plot area's axis labels are outside the box.
    pub inner: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Title {
    /// The paragraphs, each its runs of text and their looks. Empty where the
    /// title takes its words from the series.
    pub paragraphs: Vec<Vec<(String, TextLook)>>,
    pub look: TextLook,
    pub format: Format,
    pub manual: Option<Manual>,
    pub overlay: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LegendPlace {
    #[default]
    Right,
    Left,
    Top,
    Bottom,
    TopRight,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Legend {
    pub place: LegendPlace,
    pub look: TextLook,
    pub format: Format,
    pub manual: Option<Manual>,
    pub overlay: bool,
    /// The entries that are not shown, by their index.
    pub hidden: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plot {
    Bar,
    Line,
    Area,
    Pie,
    Doughnut,
    /// A pie with its last points in a second pie or a bar.
    OfPie {
        bar: bool,
    },
    Scatter,
    Bubble,
    Radar,
    Stock,
    Surface,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Grouping {
    #[default]
    Standard,
    Clustered,
    Stacked,
    PercentStacked,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LabelPlace {
    #[default]
    Best,
    Centre,
    InsideEnd,
    InsideBase,
    OutsideEnd,
    Above,
    Below,
    Left,
    Right,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Labels {
    pub value: bool,
    pub category: bool,
    pub series: bool,
    pub percent: bool,
    pub bubble_size: bool,
    pub key: bool,
    pub deleted: bool,
    pub place: Option<LabelPlace>,
    pub number_format: Option<String>,
    pub separator: Option<String>,
    /// Words typed in place of the label.
    pub text: Option<String>,
    pub look: TextLook,
    pub format: Format,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Marker {
    /// `none`, `auto` or a shape's name.
    pub symbol: Option<String>,
    pub size: Option<f64>,
    pub format: Format,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Point {
    pub index: u32,
    pub format: Format,
    pub marker: Option<Marker>,
    pub explosion: Option<f64>,
    pub invert_if_negative: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TrendKind {
    Linear,
    Exponential,
    Logarithmic,
    Power,
    Polynomial(u32),
    MovingAverage(u32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Trendline {
    pub kind: TrendKind,
    pub name: Option<String>,
    pub forward: f64,
    pub backward: f64,
    pub intercept: Option<f64>,
    pub show_equation: bool,
    pub show_r_squared: bool,
    pub format: Format,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ErrorAmount {
    Fixed(f64),
    Percent(f64),
    Deviations(f64),
    StandardError,
    Custom {
        plus: Vec<Option<f64>>,
        minus: Vec<Option<f64>>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ErrorBars {
    /// Along the categories (or x values) rather than the values.
    pub along_x: bool,
    pub plus: bool,
    pub minus: bool,
    pub amount: ErrorAmount,
    pub cap: bool,
    pub format: Format,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Series {
    pub index: u32,
    pub order: u32,
    pub name: Option<String>,
    /// The category labels, where they are words or formatted numbers.
    pub categories: Vec<Option<String>>,
    /// The category values where they are numbers (dates among them).
    pub category_numbers: Vec<Option<f64>>,
    pub category_format: Option<String>,
    pub values: Vec<Option<f64>>,
    pub value_format: Option<String>,
    pub x_values: Vec<Option<f64>>,
    pub sizes: Vec<Option<f64>>,
    pub format: Format,
    pub marker: Option<Marker>,
    pub points: Vec<Point>,
    pub labels: Option<Labels>,
    pub point_labels: Vec<(u32, Labels)>,
    pub trendlines: Vec<Trendline>,
    pub error_bars: Vec<ErrorBars>,
    pub smooth: bool,
    pub invert_if_negative: bool,
    pub explosion: f64,
}

impl Series {
    pub fn point(&self, index: u32) -> Option<&Point> {
        self.points.iter().find(|p| p.index == index)
    }
}

/// One chart type within the plot area, with the series drawn that way.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub plot: Plot,
    pub three_d: bool,
    pub grouping: Grouping,
    /// Bars that run along the horizontal axis.
    pub horizontal: bool,
    pub vary_colours: bool,
    /// Percent of a bar's width.
    pub gap_width: f64,
    /// Percent of a three-dimensional body's depth left between rows.
    pub gap_depth: f64,
    /// Percent of a bar's width.
    pub overlap: f64,
    /// Degrees clockwise from twelve o'clock.
    pub first_slice: f64,
    /// Percent of the ring's outer size.
    pub hole: f64,
    /// Percent.
    pub bubble_scale: f64,
    /// The points that stand in the second pie or bar.
    pub second: Vec<usize>,
    /// Percent of the first pie's size.
    pub second_size: f64,
    /// Whether line and scatter points are marked.
    pub markers: bool,
    /// Whether scatter points are joined.
    pub lines: bool,
    pub filled: bool,
    pub wireframe: bool,
    /// The bar shape of a three-dimensional chart (`box`, `cylinder`, ...).
    pub shape: String,
    pub labels: Option<Labels>,
    pub axes: Vec<u32>,
    pub series: Vec<Series>,
    pub drop_lines: Option<Format>,
    pub high_low_lines: Option<Format>,
    pub up_down_bars: Option<(Format, Format)>,
    pub series_lines: Option<Format>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AxisKind {
    #[default]
    Value,
    Category,
    Date,
    Series,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Side {
    #[default]
    Bottom,
    Left,
    Top,
    Right,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Crosses {
    #[default]
    AutoZero,
    Minimum,
    Maximum,
    At(f64),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TickMark {
    #[default]
    None,
    In,
    Out,
    Cross,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Axis {
    pub id: u32,
    pub kind: AxisKind,
    pub side: Side,
    pub deleted: bool,
    pub reversed: bool,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub log_base: Option<f64>,
    pub major: Option<f64>,
    pub minor: Option<f64>,
    /// Days, months or years: the unit of a date axis.
    pub base_unit: Option<String>,
    pub crosses: Crosses,
    pub cross_axis: u32,
    /// Whether the other axis crosses between categories.
    pub between: bool,
    pub number_format: Option<String>,
    pub source_linked: bool,
    pub major_gridlines: Option<Format>,
    pub minor_gridlines: Option<Format>,
    pub major_mark: TickMark,
    pub minor_mark: TickMark,
    /// Whether the labels are not shown.
    pub no_labels: bool,
    pub labels_low: bool,
    pub labels_high: bool,
    /// Categories per label and per mark.
    pub label_skip: Option<usize>,
    pub mark_skip: Option<usize>,
    pub format: Format,
    pub look: TextLook,
    pub title: Option<Title>,
    /// The unit values are shown in (thousands, millions).
    pub display_unit: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    /// Degrees of tilt.
    pub rotate_x: f64,
    /// Degrees of turn.
    pub rotate_y: f64,
    pub right_angle: bool,
    /// Percent of the width.
    pub depth: f64,
    /// Percent of the width, where the chart gives one.
    pub height: Option<f64>,
    /// The angle of view in degrees.
    pub perspective: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Blanks {
    #[default]
    Gap,
    Zero,
    Span,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DataTable {
    pub horizontal: bool,
    pub vertical: bool,
    pub outline: bool,
    pub keys: bool,
    pub look: TextLook,
    pub format: Format,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Model {
    pub date1904: bool,
    /// The system's short date as a format code, where the app gave one.
    pub short_date: Option<String>,
    pub title: Option<Title>,
    pub title_deleted: bool,
    pub legend: Option<Legend>,
    pub plot_manual: Option<Manual>,
    pub groups: Vec<Group>,
    pub axes: Vec<Axis>,
    pub blanks: Blanks,
    pub space: Format,
    pub plot: Format,
    pub floor: Format,
    pub wall: Format,
    pub data_table: Option<DataTable>,
    /// The text every part of the chart takes unless it says otherwise.
    pub look: TextLook,
    pub view: Option<View>,
    /// `c:style`, 1 to 48, which says the colours series take.
    pub style: u32,
}

impl Model {
    pub fn axis(&self, id: u32) -> Option<&Axis> {
        self.axes.iter().find(|a| a.id == id)
    }
}
