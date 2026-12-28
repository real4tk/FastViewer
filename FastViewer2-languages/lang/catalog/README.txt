FastViewer 2.0's text catalog: every text the app shows, in American English (en), Dutch (nl) and Russian (ru).
Built into fvlang with include_str! (lang\src\catalog.rs FILES lists the files); parsed once on first use.

FORMAT
  # comment                 (a line starting with "# ")
  ## Section                a heading: groups entries for the review lists
  key kind place...         an entry, at the start of a line: a stable key, how it is shown, where it lives in 2.0
    en Text                 indented: one line per language; the text is everything after the tag and ONE space
    nl Tekst                (leading spaces after that are kept: "en   ·  shuffle stays on" starts with two)
    ru Текст
    en.one {n} file         plurals: en/nl one + other; ru one + few + many (CLDR: 1, 21 one; 2-4, 22-24 few; rest many)
    en.other {n} files
    note Anything           for the reader and the connecting chat
  No line breaks inside a text. Placeholders are {name}; every language uses the same ones (the tests check).
  Keys: letters, digits and dots, never renamed once the app uses them (a new wording gets the same key).

KINDS (what the measuring checks; fvlang measure)
  menu, menuh     a menu line / a menu heading                        14/400, menus grow (at most window - 16)
  dd              a drop-down option, 220 wide                         168 for the text
  seg=<group>     one option of a segmented control (group = the row)  (widest + 28) x n + 6, beside the label
  btn, btn96      a button / the fixed 96-wide one (Settings Done)     btn96: 72 for the text
  cardbtn         an editor card button                                chars x 7.4 + 28 (a code note: measure it)
  dlgbtn          a dialog button                                      ~158 when two share the dialog
  fixed=N         any text with a fixed N DIPs of room
  bar             a top bar label (shown at 620 and wider)
  trimbar, trimhint, cropbar, gridbtn   the trim bar / its hint / the crop bar / the All files header buttons:
                  measured as one row (results\measure.md "Bars")
  rail            a Settings page name in the left list               ~162 for the text
  title, sub, strong, label, row, desc, info, card, dialog, dlgtitle, toast, tip
                  text that wraps or is cut with "…": measured only against English (the "much wider" list)
  key             a key name (key box 160)
  name            only for screen readers (never drawn)
  words           Settings search words (never drawn)
  win             drawn by Windows (registry descriptions, file dialogs)
  msg             a sentence made in English by engine / captions / system; fvlang::message() finds it
  msgpart         a part of such a sentence (an exact one works anywhere, a pattern one only inside a sentence)
  gram            a grammar phrase of the word dictionary (never found by tr(): "it", "number" mean other things there)
  unit, fmt, month  number, size, date and time formats (fvlang::fmt)

STYLE
  Dutch: informal "je", Microsoft's current Dutch words (Opslaan als, Instellingen, Prullenbak, Verkenner).
  Russian: Microsoft's style: "е" not "ё", polite imperatives (Выберите, Нажмите), «» quotes, Параметры, Корзина,
  Проводник. Look names Halo, Ink, Liquid Glass stay as names.
