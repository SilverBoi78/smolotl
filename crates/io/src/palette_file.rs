use crate::image_file::decode_png;
use crate::{Result, invalid};
use pixel_core::{Color, MAX_PALETTE};
use std::fmt::Write;
use std::path::Path;

/// Extensions of the palette files that can be opened.
pub const PALETTE_EXTENSIONS: [&str; 5] = ["gpl", "hex", "pal", "txt", "png"];

/// Reads the palettes that Lospec offers: GIMP, hex list, JASC, Paint.NET, and
/// pictures, whose colours are taken in reading order. The content decides.
pub fn open_palette(bytes: &[u8]) -> Result<Vec<Color>> {
    let mut colors = vec![];
    let mut add = |c: Color| {
        if c.a != 0 && !colors.contains(&c) {
            colors.push(c);
        }
        if colors.len() > MAX_PALETTE {
            return Err(invalid(format!("it has more than {MAX_PALETTE} colours")));
        }
        Ok(())
    };
    if bytes.starts_with(b"\x89PNG") {
        let mut last = Color::CLEAR;
        for c in decode_png(bytes)?.colors {
            if c != last {
                add(c)?;
                last = c;
            }
        }
    } else {
        let text = std::str::from_utf8(bytes).map_err(|_| invalid("it is not a palette"))?;
        let mut lines = text.trim_start_matches('\u{feff}').lines().map(str::trim).filter(|l| !l.is_empty()).peekable();
        let first = lines.peek().copied().unwrap_or_default();
        let (gimp, jasc) = (first == "GIMP Palette", first == "JASC-PAL");
        if gimp || jasc {
            // JASC files continue with a version and the number of colours.
            for line in lines.skip(if jasc { 3 } else { 1 }) {
                if gimp && (line.starts_with('#') || line.starts_with("Name:") || line.starts_with("Columns:")) {
                    continue;
                }
                let mut parts = line.split_whitespace().map(|n| n.parse::<u8>().ok());
                let mut next = || parts.next().flatten().ok_or_else(|| invalid(format!("“{line}” is not a colour")));
                add(Color::rgb(next()?, next()?, next()?))?;
            }
        } else {
            for line in lines.filter(|l| !l.starts_with(';')) {
                // Paint.NET puts the opacity first.
                let c = match line.as_bytes() {
                    [_, _, _, _, _, _, _, _] if line.is_ascii() => {
                        Color::from_hex(&format!("{}{}", &line[2..], &line[..2]))
                    }
                    _ => Color::from_hex(line),
                };
                add(c.ok_or_else(|| {
                    invalid(format!("“{}” is not a colour", line.chars().take(20).collect::<String>()))
                })?)?;
            }
        }
    }
    if colors.is_empty() {
        return Err(invalid("it has no colours"));
    }
    Ok(colors)
}

/// A hex list if the name ends in `.hex`, otherwise a GIMP palette. Neither
/// stores opacity.
pub fn write_palette(colors: &[Color], path: &Path) -> Vec<u8> {
    let mut out = String::new();
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("hex")) {
        colors.iter().for_each(|c| writeln!(out, "{:02x}{:02x}{:02x}", c.r, c.g, c.b).unwrap());
    } else {
        let name = path.file_stem().unwrap_or_default().to_string_lossy().replace(['\n', '\r'], " ");
        write!(out, "GIMP Palette\nName: {name}\nColumns: 4\n#\n").unwrap();
        colors.iter().for_each(|c| writeln!(out, "{:3} {:3} {:3}\t{}", c.r, c.g, c.b, &c.to_hex()[1..7]).unwrap());
    }
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO: [Color; 2] = [Color::rgb(0x1a, 0x1c, 0x2c), Color::rgb(255, 0, 7)];

    #[test]
    fn every_kind_opens() {
        for text in [
            "GIMP Palette\n#Palette Name: Two\nName: 2\nColumns: 4\n# hi\n 26  28  44\t1a1c2c\n255\t0\t7\tUntitled red\n",
            "JASC-PAL\r\n0100\r\n2\r\n26 28 44\r\n255 0 7\r\n",
            "1a1c2c\nff0007\nff0007\n",
            "\u{feff}#1A1C2C\r\n\r\n#FF0007",
            ";paint.net Palette File\n;Colors: 2\nFF1a1c2c\nFFff0007\n",
        ] {
            assert_eq!(open_palette(text.as_bytes()).unwrap(), TWO, "{text}");
        }
        let png = crate::encode_png(3, 1, &[TWO[0], Color::CLEAR, TWO[1]]).unwrap();
        assert_eq!(open_palette(&png).unwrap(), TWO);
        for name in ["a.gpl", "a.hex", "a.HEX"] {
            assert_eq!(open_palette(&write_palette(&TWO, Path::new(name))).unwrap(), TWO);
        }
    }

    #[test]
    fn other_files_are_refused() {
        let many: String = (0..300).map(|i| format!("{i:06x}\n")).collect();
        for bad in
            ["", "hello", "GIMP Palette\n1 2\n", "GIMP Palette\n1 2 300", "JASC-PAL\n0100", "éééé", "aéaéaé", &many]
        {
            assert!(open_palette(bad.as_bytes()).is_err(), "{bad}");
        }
        assert!(open_palette(&[0xff, 0xfe, 0x80]).is_err());
    }
}
