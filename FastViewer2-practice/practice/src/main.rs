//! fvpractice.exe: the lib on the command line, for tests and a look at a word list. Reads the word list, never writes it.
use fvpractice::*;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let s: Vec<&str> = a.iter().map(|s| s.as_str()).collect();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let clock = Clock { now, utc_offset: 0 };
    match s[..] {
        // every word's card as it would be asked
        ["cards", file] => {
            let words = words::read(Path::new(file), "ru").expect("the word list can't be read");
            for w in &words {
                match Card::new(w) {
                    Some(c) => {
                        let (ch, right) = c.choices(w, &words, now as u64);
                        println!("{:?}\n    {} ({}) = {}\n    {}\n    {} [{}]", c.prompt, c.word, c.base.clone().unwrap_or_default(), c.meaning, c.line_tr, ch.join(" / "), right + 1);
                        if let Some((m, right)) = c.meanings(w, &words, now as u64) {
                            println!("    {} [{}]", m.join(" / "), right + 1);
                        }
                    }
                    None => println!("nothing to ask with: {}", w.lemma),
                }
            }
        }
        // the four meanings, for tools/check.py: word, kind, whole meaning, right one, wrong ones
        ["meanings", file] => {
            let words = words::read(Path::new(file), "ru").expect("the word list can't be read");
            for w in &words {
                if let Some((mut m, right)) = Card::new(w).and_then(|c| c.meanings(w, &words, 1)) {
                    let r = m.remove(right);
                    println!("{}\t{}\t{}\t{r}\t{}", w.lemma, w.kind, w.meaning, m.join("\t"));
                }
            }
        }
        // what is due and when
        ["due", file, progress] => {
            let words = words::read(Path::new(file), "ru").expect("the word list can't be read");
            let p = Progress::open(Path::new(progress)).expect("the progress file can't be read");
            for w in &words {
                match p.state(&w.id()) {
                    Some(s) => println!("{}: in {} days, stability {:.1}, difficulty {:.1}, asked {}, missed {}, next {:?}", w.lemma, s.due - clock.day(), s.memory.stability, s.memory.difficulty, s.answers, s.missed, s.next()),
                    None => println!("{}: new", w.lemma),
                }
            }
        }
        _ => println!("fvpractice cards <words.jsonl>\nfvpractice meanings <words.jsonl>\nfvpractice due <words.jsonl> <practice.jsonl>"),
    }
}
