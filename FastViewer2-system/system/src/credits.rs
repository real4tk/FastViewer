// Settings > About > Credits: what FastViewer 2.0 is made with. 1.x 1.28.0 added this card because the Parakeet
// model's CC BY 4.0 licence asks for the credit (with the licence link and that it was changed); the rest is
// courtesy plus the MIT/Apache notices of the Rust libraries built into the exe (those notices also go into the
// release zip as "Third-party licences.txt": `fvsys licences`).

#[derive(Debug, Clone)]
pub struct Credit {
    /// What it does in FastViewer ("Automatic captions").
    pub for_what: &'static str,
    /// The work and who made it.
    pub what: &'static str,
    pub licence: &'static str,
    /// A link the licence asks for, or the project's page.
    pub link: &'static str,
    /// Only used once that add-on is downloaded (None = built in).
    pub add_on: Option<&'static str>,
}

pub fn credits() -> Vec<Credit> {
    vec![
        Credit { for_what: "Automatic captions", what: "Whisper by OpenAI, run by whisper.cpp", licence: "MIT", link: "github.com/ggml-org/whisper.cpp", add_on: Some("Whisper") },
        Credit {
            for_what: "Faster captions",
            what: "Parakeet TDT 0.6B v3 by NVIDIA, used as the GGUF Q8_0 conversion by handy-computer (changed: converted and made smaller), run by transcribe.cpp (MIT)",
            licence: "CC BY 4.0",
            link: "creativecommons.org/licenses/by/4.0",
            add_on: Some("Parakeet"),
        },
        Credit { for_what: "English translation", what: "Hy-MT2-1.8B by Tencent, run by llama.cpp (MIT)", licence: "Apache 2.0", link: "huggingface.co/tencent/Hy-MT2-1.8B-GGUF", add_on: Some("Translate") },
        Credit {
            for_what: "Word dictionary",
            what: "Wiktionary, through kaikki.org by Tatu Ylonen, and FrequencyWords by Hermit Dave (changed: put together in one file), read with SQLite (public domain)",
            licence: "CC BY-SA 4.0",
            link: "creativecommons.org/licenses/by-sa/4.0",
            add_on: Some("Dictionary"),
        },
        Credit { for_what: "Example sentences", what: "Tatoeba (more about the sources in SOURCES.txt, in the dictionary's folder)", licence: "CC BY 2.0 FR", link: "creativecommons.org/licenses/by/2.0/fr", add_on: Some("Dictionary") },
        Credit { for_what: "Word practice", what: "FSRS-6 by Open Spaced Repetition, which decides when a word comes back", licence: "MIT", link: "github.com/open-spaced-repetition/py-fsrs", add_on: None },
        Credit { for_what: "Word practice", what: "Wiktionary's meanings, used to check the wrong answers to pick from", licence: "CC BY-SA 4.0", link: "creativecommons.org/licenses/by-sa/4.0", add_on: None },
        Credit { for_what: "Smoother video", what: "RIFE by hzwer, run by rife-ncnn-vulkan", licence: "MIT", link: "github.com/nihui/rife-ncnn-vulkan", add_on: Some("Smooth") },
        Credit { for_what: "Smoother video", what: "FFmpeg (the essentials build by Gyan Doshi), run as a separate program", licence: "GPL v3", link: "ffmpeg.org", add_on: Some("Smooth") },
        Credit { for_what: "Icons", what: "Some icon shapes from Tabler Icons", licence: "MIT", link: "tabler.io/icons", add_on: None },
        Credit { for_what: "Font", what: "Inter by Rasmus Andersson", licence: "SIL Open Font License 1.1", link: "rsms.me/inter", add_on: None },
        Credit { for_what: "Windows access", what: "windows-rs by Microsoft", licence: "MIT or Apache 2.0", link: "github.com/microsoft/windows-rs", add_on: None },
        Credit { for_what: "Screen readers", what: "AccessKit", licence: "MIT or Apache 2.0", link: "accesskit.dev", add_on: None },
        Credit { for_what: "Unpacking updates", what: "miniz_oxide", licence: "MIT, Zlib or Apache 2.0", link: "github.com/Frommi/miniz_oxide", add_on: None },
    ]
}

/// The card's text in one paragraph (1.x's style: "Automatic captions: Whisper by OpenAI, run by whisper.cpp (MIT). ...").
pub fn text() -> String {
    credits().iter().map(|c| format!("{}: {} ({}{}).", c.for_what, c.what, c.licence, if c.licence.starts_with("CC") { format!(", {}", c.link) } else { String::new() })).collect::<Vec<_>>().join(" ")
}
