//! golem_menu::font against the real client's `Font` (golden/data/font.txt, written by
//! golden/font.sh from 26.2; 26.1.2 and 26.3 produce the same file).

use golem_menu::font;

#[test]
fn font_golden() {
    let text = include_str!("../golden/data/font.txt");
    let (mut n, mut bad) = (0, 0);
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        let f: Vec<&str> = line.split(' ').collect();
        let s: Vec<u16> = if f[0] == "-" { Vec::new() } else { f[0].split(',').map(|h| u16::from_str_radix(h, 16).unwrap()).collect() };
        let width: i32 = f[1].parse().unwrap();
        let bits = u32::from_str_radix(f[2], 16).unwrap();
        let max: i32 = f[3].parse().unwrap();
        let head: usize = f[4].parse().unwrap();
        let tail: usize = f[5].parse().unwrap();
        let split_width: i32 = f[6].parse().unwrap();
        let lines: Vec<(usize, usize)> = if f[7] == "-" {
            Vec::new()
        } else {
            f[7].split(',').map(|r| r.split_once('-').map(|(a, b)| (a.parse().unwrap(), b.parse().unwrap())).unwrap()).collect()
        };
        let got = (font::width(&s), font::string_width(&s).to_bits(), font::plain_head_by_width(&s, max).len(), font::plain_tail_by_width(&s, max).len(), font::split_lines(&s, split_width));
        let want = (width, bits, head, tail, lines);
        n += 1;
        if got != want {
            bad += 1;
            if bad <= 5 {
                eprintln!("{}: vanilla {:?} golem {:?}", f[0], want, got);
            }
        }
    }
    eprintln!("font: {}/{} cases exact", n - bad, n);
    assert!(n > 1000 && bad == 0);
}
