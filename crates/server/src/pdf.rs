//! Small PDF writer for the audit report: A4, Helvetica (available in every PDF viewer,
//! nothing embedded), umlauts via WinAnsi, headings, wrapped paragraphs, tables with
//! multi-line cells and repeated header, page numbers and a signature field.

const PAGE_W: f32 = 595.28;
const PAGE_H: f32 = 841.89;
const MARGIN: f32 = 50.0;
const BOTTOM: f32 = 60.0;

/// Widths of the standard font Helvetica (regular, bold) in 1/1000 of the font size for 32–126.
const REGULAR: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556,
    556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833,
    722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556,
    556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334,
    260, 334, 584,
];
const BOLD: [u16; 95] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556,
    556, 556, 556, 333, 333, 584, 584, 584, 611, 975, 722, 722, 722, 722, 667, 611, 778, 722, 278, 556, 722, 611, 833,
    722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 333, 278, 333, 584, 556, 333, 556, 611, 556, 611,
    556, 333, 611, 611, 278, 278, 556, 278, 889, 611, 611, 611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389,
    280, 389, 584,
];

/// Characters in WinAnsi (Windows-1252); anything unknown becomes "?".
fn win_ansi(c: char) -> u8 {
    match c {
        ' '..='~' => c as u8,
        '€' => 0x80,
        '‚' => 0x82,
        '„' => 0x84,
        '…' => 0x85,
        '‘' => 0x91,
        '’' => 0x92,
        '“' => 0x93,
        '”' => 0x94,
        '•' => 0x95,
        '–' => 0x96,
        '—' => 0x97,
        '\u{a0}'..='\u{ff}' => c as u32 as u8,
        '−' => b'-',
        '→' => b'>',
        _ => b'?',
    }
}

fn char_width(byte: u8, bold: bool) -> u16 {
    let table = if bold { &BOLD } else { &REGULAR };
    match byte {
        32..=126 => table[(byte - 32) as usize],
        0x84 | 0x93 | 0x94 | 0x82 | 0x91 | 0x92 => {
            if bold {
                500
            } else {
                333
            }
        }
        0x96 | 0x80 => 556,
        0x97 | 0x85 => 1000,
        0x95 | 0xb7 => 350,
        0xc4 | 0xc5 => {
            if bold {
                722
            } else {
                667
            }
        }
        0xd6 => 778,
        0xdc => 722,
        0xdf => 611,
        0xe4 | 0xe9 | 0xe8 | 0xe0 | 0xe1 => 556,
        0xf6 | 0xfc => {
            if bold {
                611
            } else {
                556
            }
        }
        0xd7 => 584,
        _ => 556,
    }
}

pub fn text_width(text: &str, size: f32, bold: bool) -> f32 {
    text.chars().map(|c| char_width(win_ansi(c), bold) as f32).sum::<f32>() * size / 1000.0
}

fn escape(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() + 8);
    for c in text.chars() {
        let byte = win_ansi(c);
        if matches!(byte, b'(' | b')' | b'\\') {
            out.push(b'\\');
        }
        out.push(byte);
    }
    out
}

/// Wraps text into lines that fit into `width` (at spaces, mid-word if necessary).
pub fn wrap(text: &str, width: f32, size: f32, bold: bool) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        for word in paragraph.split(' ') {
            let candidate = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if text_width(&candidate, size, bold) <= width {
                line = candidate;
                continue;
            }
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            // A word that is too long on its own is split.
            let mut chunk = String::new();
            for c in word.chars() {
                chunk.push(c);
                if text_width(&chunk, size, bold) > width && chunk.chars().count() > 1 {
                    let last = chunk.pop().expect("at least two characters");
                    lines.push(std::mem::take(&mut chunk));
                    chunk.push(last);
                }
            }
            line = chunk;
        }
        lines.push(line);
    }
    lines
}

pub struct Doc {
    title: String,
    pages: Vec<Vec<u8>>,
    current: Vec<u8>,
    y: f32,
}

impl Doc {
    pub fn new(title: &str) -> Self {
        Self { title: title.to_string(), pages: Vec::new(), current: Vec::new(), y: PAGE_H - MARGIN }
    }

    fn new_page(&mut self) {
        let page = std::mem::take(&mut self.current);
        self.pages.push(page);
        self.y = PAGE_H - MARGIN;
    }

    /// New page if less than `height` space remains.
    pub fn ensure(&mut self, height: f32) {
        if self.y - height < BOTTOM {
            self.new_page();
        }
    }

    fn put(&mut self, x: f32, y: f32, text: &str, size: f32, bold: bool, gray: bool) {
        let font = if bold { "F2" } else { "F1" };
        let color = if gray { "0.42 0.44 0.47 rg" } else { "0.08 0.09 0.11 rg" };
        self.current.extend_from_slice(format!("BT {color} /{font} {size:.1} Tf {x:.2} {y:.2} Td (").as_bytes());
        self.current.extend_from_slice(&escape(text));
        self.current.extend_from_slice(b") Tj ET\n");
    }

    fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, gray: f32) {
        self.current
            .extend_from_slice(format!("{gray:.2} G {width:.2} w {x1:.2} {y1:.2} m {x2:.2} {y2:.2} l S\n").as_bytes());
    }

    pub fn title(&mut self, text: &str, sub: &str) {
        self.put(MARGIN, self.y - 20.0, text, 20.0, true, false);
        self.y -= 34.0;
        for line in wrap(sub, PAGE_W - 2.0 * MARGIN, 9.5, false) {
            self.put(MARGIN, self.y, &line, 9.5, false, true);
            self.y -= 13.0;
        }
        self.y -= 4.0;
        self.line(MARGIN, self.y, PAGE_W - MARGIN, self.y, 1.2, 0.1);
        self.y -= 18.0;
    }

    pub fn heading(&mut self, text: &str) {
        self.ensure(60.0);
        self.y -= 6.0;
        self.put(MARGIN, self.y, text, 13.0, true, false);
        self.y -= 18.0;
    }

    pub fn paragraph(&mut self, text: &str, gray: bool) {
        for line in wrap(text, PAGE_W - 2.0 * MARGIN, 9.5, false) {
            self.ensure(14.0);
            self.put(MARGIN, self.y, &line, 9.5, false, gray);
            self.y -= 13.0;
        }
        self.y -= 4.0;
    }

    /// Table with column shares (sum 1.0). Empty tables show `empty`.
    pub fn table(&mut self, headers: &[&str], shares: &[f32], rows: &[Vec<String>], empty: &str) {
        let total = PAGE_W - 2.0 * MARGIN;
        let widths: Vec<f32> = shares.iter().map(|s| s * total).collect();
        let size = 8.5;
        let lead = 11.0;
        let pad = 4.0;
        let header = |doc: &mut Doc| {
            doc.ensure(40.0);
            let mut x = MARGIN;
            for (i, h) in headers.iter().enumerate() {
                doc.put(x + 2.0, doc.y, h, size, true, false);
                x += widths[i];
            }
            doc.y -= 5.0;
            doc.line(MARGIN, doc.y, MARGIN + total, doc.y, 0.8, 0.1);
            doc.y -= lead;
        };
        header(self);
        if rows.is_empty() {
            self.put(MARGIN + 2.0, self.y, empty, size, false, true);
            self.y -= lead + 6.0;
            return;
        }
        for row in rows {
            let cells: Vec<Vec<String>> =
                row.iter().enumerate().map(|(i, cell)| wrap(cell, widths[i] - 2.0 * pad, size, false)).collect();
            let lines = cells.iter().map(Vec::len).max().unwrap_or(1).max(1);
            let height = (lines as f32 - 1.0) * lead + pad;
            if self.y - height < BOTTOM {
                self.new_page();
                header(self);
            }
            let top = self.y;
            let mut x = MARGIN;
            for (i, cell) in cells.iter().enumerate() {
                for (n, line) in cell.iter().enumerate() {
                    self.put(x + 2.0, top - n as f32 * lead, line, size, false, false);
                }
                x += widths[i];
            }
            // Separator line under the row, next baseline one line height lower.
            let bottom = top - height;
            self.line(MARGIN, bottom, MARGIN + total, bottom, 0.3, 0.8);
            self.y = bottom - lead + 1.0;
        }
        self.y -= 8.0;
    }

    /// Field for name, date and signature.
    pub fn signature(&mut self, lines: &[&str]) {
        self.ensure(40.0 * lines.len() as f32 + 20.0);
        self.y -= 10.0;
        for label in lines {
            self.y -= 26.0;
            self.line(MARGIN, self.y, MARGIN + 260.0, self.y, 0.6, 0.2);
            self.put(MARGIN, self.y - 11.0, label, 8.5, false, true);
            self.y -= 14.0;
        }
    }

    /// Finished PDF with footer ("Title · Page x of n").
    pub fn finish(mut self) -> Vec<u8> {
        if !self.current.is_empty() || self.pages.is_empty() {
            self.new_page();
        }
        let count = self.pages.len();
        let title = self.title.clone();
        let mut pages = std::mem::take(&mut self.pages);
        for (i, page) in pages.iter_mut().enumerate() {
            let footer = format!("{title} · Seite {} von {count}", i + 1);
            let mut doc = Doc::new(&title);
            doc.line(MARGIN, 40.0, PAGE_W - MARGIN, 40.0, 0.3, 0.75);
            doc.put(MARGIN, 28.0, &footer, 7.5, false, true);
            page.extend_from_slice(&doc.current);
        }

        let mut out: Vec<u8> = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
        let mut offsets: Vec<usize> = Vec::new();
        let object = |out: &mut Vec<u8>, offsets: &mut Vec<usize>, body: &[u8]| {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", offsets.len()).as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        };
        // 1 catalog, 2 page tree, 3 and 4 fonts, 5 info, then per page: page and content.
        let first_page = 6;
        let kids: Vec<String> = (0..count).map(|i| format!("{} 0 R", first_page + 2 * i)).collect();
        object(&mut out, &mut offsets, b"<< /Type /Catalog /Pages 2 0 R >>");
        object(
            &mut out,
            &mut offsets,
            format!("<< /Type /Pages /Kids [{}] /Count {count} >>", kids.join(" ")).as_bytes(),
        );
        object(
            &mut out,
            &mut offsets,
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        );
        object(
            &mut out,
            &mut offsets,
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>",
        );
        let mut info = b"<< /Title (".to_vec();
        info.extend_from_slice(&escape(&title));
        info.extend_from_slice(b") /Producer (Pakt) >>");
        object(&mut out, &mut offsets, &info);
        for (i, content) in pages.iter().enumerate() {
            let content_id = first_page + 2 * i + 1;
            object(
                &mut out,
                &mut offsets,
                format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PAGE_W} {PAGE_H}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {content_id} 0 R >>"
                )
                .as_bytes(),
            );
            let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
            stream.extend_from_slice(content);
            stream.extend_from_slice(b"\nendstream");
            object(&mut out, &mut offsets, &stream);
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes());
        for offset in &offsets {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!("trailer\n<< /Size {} /Root 1 0 R /Info 5 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1)
                .as_bytes(),
        );
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn umlauts_and_escapes() {
        assert_eq!(escape("Größe (ä)"), b"Gr\xf6\xdfe \\(\xe4\\)".to_vec());
        assert_eq!(escape("„a“ – €"), b"\x84a\x93 \x96 \x80".to_vec());
        assert_eq!(win_ansi('漢'), b'?');
    }

    #[test]
    fn wraps_long_text() {
        let lines = wrap("Ein ziemlich langer Satz, der umbrechen muss", 80.0, 10.0, false);
        assert!(lines.len() > 1);
        assert!(lines.iter().all(|l| text_width(l, 10.0, false) <= 80.0));
        let word = wrap("Donaudampfschifffahrtsgesellschaftskapitän", 50.0, 10.0, false);
        assert!(word.len() > 1, "words that are too long are split");
    }

    #[test]
    fn builds_a_valid_looking_pdf() {
        let mut doc = Doc::new("Prüfbericht");
        doc.title("Prüfbericht", "Stand heute");
        doc.heading("Rollen");
        let rows: Vec<Vec<String>> = (0..120).map(|i| vec![format!("Rolle {i}"), "Vertrieb".into()]).collect();
        doc.table(&["Name", "Bereich"], &[0.5, 0.5], &rows, "keine");
        doc.signature(&["Geprüft von", "Datum, Unterschrift"]);
        let pdf = doc.finish();
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.starts_with("%PDF-1.4"));
        assert!(text.contains("/Count 3") || text.contains("/Count 4"), "multiple pages");
        assert!(text.trim_end().ends_with("%%EOF"));
        // Every entry of the cross-reference table points to the start of an object.
        let xref_at: usize = text.rsplit("startxref\n").next().unwrap().lines().next().unwrap().parse().unwrap();
        assert!(pdf[xref_at..].starts_with(b"xref"));
        for (n, line) in text[xref_at..].lines().skip(3).take_while(|l| l.ends_with(" n ")).enumerate() {
            let offset: usize = line[..10].parse().unwrap();
            assert!(pdf[offset..].starts_with(format!("{} 0 obj", n + 1).as_bytes()));
        }
    }
}
