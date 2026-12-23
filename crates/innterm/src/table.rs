use std::fmt::Display;

use unicode_width::UnicodeWidthStr;

use crate::{dim, print};

/// Rows of cells in aligned columns. Cells can be painted.
pub struct Table {
    header: Vec<String>,
    rows: Vec<Vec<String>>,
}

impl Table {
    pub fn new<const N: usize>(header: [&str; N]) -> Self {
        Self {
            header: header.map(|cell| dim(cell).to_string()).into(),
            rows: Vec::new(),
        }
    }

    pub fn row<const N: usize>(&mut self, cells: [&dyn Display; N]) {
        self.rows.push(cells.map(ToString::to_string).into());
    }

    /// Prints it to stdout.
    pub fn print(&self) {
        print!("{}", self.text());
    }

    fn text(&self) -> String {
        let rows = || std::iter::once(&self.header).chain(&self.rows);
        let columns = rows().map(Vec::len).max().unwrap_or(0);
        let widths: Vec<usize> = (0..columns)
            .map(|column| rows().filter_map(|row| row.get(column)).map(|cell| width(cell)).max().unwrap_or(0))
            .collect();
        let mut text = String::new();
        for row in rows() {
            for (column, cell) in row.iter().enumerate() {
                text += cell;
                if column + 1 < row.len() {
                    text += &" ".repeat(widths[column] - width(cell) + 2);
                }
            }
            text.push('\n');
        }
        text
    }
}

fn width(cell: &str) -> usize {
    anstream::adapter::strip_str(cell).to_string().width()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::green;

    #[test]
    fn aligns_painted_cells() {
        let mut table = Table::new(["Name", "Version", "About"]);
        table.row([&"a", &green("1.0.0"), &"First"]);
        table.row([&"longer", &"2", &"Second"]);
        let text = anstream::adapter::strip_str(&table.text()).to_string();
        assert_eq!(text, "Name    Version  About\na       1.0.0    First\nlonger  2        Second\n");
    }
}
