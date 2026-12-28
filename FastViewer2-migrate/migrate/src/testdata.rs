// For the tests and fvmig: a 1.x settings.ini rebuilt from a 2.0 beta's settings file.
//
// Claude's shell can't read the user's real %APPDATA%\FastViewer\settings.ini (it sees an old 15 Nov copy). The 2.0
// beta copied that file on its first start, so its 1.x lines are the user's 1.x choices from then (plus what the user
// changed in the beta). Those lines, with the user's Custom look as 1.x has it (an .fvlook file),
// written the way 1.x writes settings.ini, give a file like the real one. It is clearly not the real one: the user
// can drop a copy of a real file into the tests' own folder and every check runs on it as well.
use crate::ini::kv;
use crate::look;
use crate::v1::{self, V1};

pub fn rebuild_1x_settings(beta_text: &str, fvlook_text: &str) -> String {
    let mut text = String::new();
    for l in beta_text.lines() {
        if let Some((k, _)) = kv(l) {
            if v1::is_v1_key(k) && !look::in_block(k) {
                text += l;
                text += "\r\n";
            }
        }
    }
    if let Some(c) = look::read_fvlook(fvlook_text) {
        text += &look::lines_text(&c.lines());
    }
    V1::load(&text).save_text()
}
