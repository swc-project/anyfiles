//! ISO 639 language codes.
//!
//! The table comes from the ISO 639-2 code list of the Library of Congress
//! (<https://www.loc.gov/standards/iso639-2/ISO-639-2_utf-8.txt>). Each row
//! has the bibliographic code, the terminology code, and the ISO 639-1 code
//! when there is one. The rows are sorted by the bibliographic code.

/// The bibliographic (ISO 639-2/B) form of a three-letter code, as FFmpeg
/// reports languages, for example `"ger"` for `"deu"`. Returns `None` for a
/// code that is not in ISO 639-2. The reserved local codes `qaa` to `qtz`
/// stay as they are.
pub(crate) fn bibliographic(code: &str) -> Option<&'static str> {
    if let Some(row) = find(code) {
        return std::str::from_utf8(&row.0).ok();
    }
    let bytes = code.as_bytes();
    if is_local(bytes) {
        return None;
    }
    LANGUAGES
        .iter()
        .find(|row| row.1 == bytes)
        .and_then(|row| std::str::from_utf8(&row.0).ok())
}

/// The BCP 47 tag of a three-letter ISO 639-2 code with the shortest
/// subtag: the ISO 639-1 code when there is one, for example `"en"` for
/// `"eng"`, else the terminology code. Returns `None` for `"und"`, for the
/// codes that have no language (`"mul"`, `"zxx"`, `"mis"`), and for codes
/// that are not in ISO 639-2.
pub(crate) fn bcp47(code: &str) -> Option<String> {
    let lower = code.to_ascii_lowercase();
    if matches!(lower.as_str(), "und" | "mul" | "zxx" | "mis") {
        return None;
    }
    let bytes = lower.as_bytes();
    if is_local(bytes) {
        return Some(lower);
    }
    let row = find(&lower).or_else(|| LANGUAGES.iter().find(|row| row.1 == bytes))?;
    if row.2.is_empty() {
        std::str::from_utf8(&row.1).ok().map(str::to_owned)
    } else {
        Some(row.2.to_owned())
    }
}

/// Normalizes a BCP 47 tag that the container stores, for example
/// `"en-us"` to `"en-US"`: the case of each subtag as BCP 47 recommends, and
/// a three-letter primary language subtag in its shortest form.
pub(crate) fn normalize_bcp47(tag: &str) -> Option<String> {
    let mut parts = tag.split(['-', '_']);
    let primary = parts.next()?.to_ascii_lowercase();
    if primary.is_empty() || primary == "und" {
        return None;
    }
    let primary = if primary.len() == 3 {
        bcp47(&primary).unwrap_or(primary)
    } else {
        primary
    };
    let mut out = primary;
    for (i, part) in parts.enumerate() {
        out.push('-');
        if i == 0 && part.len() == 4 && part.bytes().all(|b| b.is_ascii_alphabetic()) {
            // A script subtag in title case.
            let mut chars = part.chars();
            if let Some(first) = chars.next() {
                out.push(first.to_ascii_uppercase());
                out.extend(chars.map(|c| c.to_ascii_lowercase()));
            }
        } else if part.len() == 2 && part.bytes().all(|b| b.is_ascii_alphabetic()) {
            out.push_str(&part.to_ascii_uppercase());
        } else {
            out.push_str(&part.to_ascii_lowercase());
        }
    }
    Some(out)
}

/// Returns `true` for the reserved local codes `qaa` to `qtz`.
fn is_local(code: &[u8]) -> bool {
    matches!(code, [b'q', b'a'..=b't', b'a'..=b'z'])
}

fn find(code: &str) -> Option<&'static ([u8; 3], [u8; 3], &'static str)> {
    let code: [u8; 3] = code.as_bytes().try_into().ok()?;
    LANGUAGES
        .binary_search_by(|row| row.0.cmp(&code))
        .ok()
        .map(|index| &LANGUAGES[index])
}

/// The bibliographic code, the terminology code, and the ISO 639-1 code.
const LANGUAGES: &[([u8; 3], [u8; 3], &str)] = &[
    (*b"aar", *b"aar", "aa"),
    (*b"abk", *b"abk", "ab"),
    (*b"ace", *b"ace", ""),
    (*b"ach", *b"ach", ""),
    (*b"ada", *b"ada", ""),
    (*b"ady", *b"ady", ""),
    (*b"afa", *b"afa", ""),
    (*b"afh", *b"afh", ""),
    (*b"afr", *b"afr", "af"),
    (*b"ain", *b"ain", ""),
    (*b"aka", *b"aka", "ak"),
    (*b"akk", *b"akk", ""),
    (*b"alb", *b"sqi", "sq"),
    (*b"ale", *b"ale", ""),
    (*b"alg", *b"alg", ""),
    (*b"alt", *b"alt", ""),
    (*b"amh", *b"amh", "am"),
    (*b"ang", *b"ang", ""),
    (*b"anp", *b"anp", ""),
    (*b"apa", *b"apa", ""),
    (*b"ara", *b"ara", "ar"),
    (*b"arc", *b"arc", ""),
    (*b"arg", *b"arg", "an"),
    (*b"arm", *b"hye", "hy"),
    (*b"arn", *b"arn", ""),
    (*b"arp", *b"arp", ""),
    (*b"art", *b"art", ""),
    (*b"arw", *b"arw", ""),
    (*b"asm", *b"asm", "as"),
    (*b"ast", *b"ast", ""),
    (*b"ath", *b"ath", ""),
    (*b"aus", *b"aus", ""),
    (*b"ava", *b"ava", "av"),
    (*b"ave", *b"ave", "ae"),
    (*b"awa", *b"awa", ""),
    (*b"aym", *b"aym", "ay"),
    (*b"aze", *b"aze", "az"),
    (*b"bad", *b"bad", ""),
    (*b"bai", *b"bai", ""),
    (*b"bak", *b"bak", "ba"),
    (*b"bal", *b"bal", ""),
    (*b"bam", *b"bam", "bm"),
    (*b"ban", *b"ban", ""),
    (*b"baq", *b"eus", "eu"),
    (*b"bas", *b"bas", ""),
    (*b"bat", *b"bat", ""),
    (*b"bej", *b"bej", ""),
    (*b"bel", *b"bel", "be"),
    (*b"bem", *b"bem", ""),
    (*b"ben", *b"ben", "bn"),
    (*b"ber", *b"ber", ""),
    (*b"bho", *b"bho", ""),
    (*b"bih", *b"bih", ""),
    (*b"bik", *b"bik", ""),
    (*b"bin", *b"bin", ""),
    (*b"bis", *b"bis", "bi"),
    (*b"bla", *b"bla", ""),
    (*b"bnt", *b"bnt", ""),
    (*b"bos", *b"bos", "bs"),
    (*b"bra", *b"bra", ""),
    (*b"bre", *b"bre", "br"),
    (*b"btk", *b"btk", ""),
    (*b"bua", *b"bua", ""),
    (*b"bug", *b"bug", ""),
    (*b"bul", *b"bul", "bg"),
    (*b"bur", *b"mya", "my"),
    (*b"byn", *b"byn", ""),
    (*b"cad", *b"cad", ""),
    (*b"cai", *b"cai", ""),
    (*b"car", *b"car", ""),
    (*b"cat", *b"cat", "ca"),
    (*b"cau", *b"cau", ""),
    (*b"ceb", *b"ceb", ""),
    (*b"cel", *b"cel", ""),
    (*b"cha", *b"cha", "ch"),
    (*b"chb", *b"chb", ""),
    (*b"che", *b"che", "ce"),
    (*b"chg", *b"chg", ""),
    (*b"chi", *b"zho", "zh"),
    (*b"chk", *b"chk", ""),
    (*b"chm", *b"chm", ""),
    (*b"chn", *b"chn", ""),
    (*b"cho", *b"cho", ""),
    (*b"chp", *b"chp", ""),
    (*b"chr", *b"chr", ""),
    (*b"chu", *b"chu", "cu"),
    (*b"chv", *b"chv", "cv"),
    (*b"chy", *b"chy", ""),
    (*b"cmc", *b"cmc", ""),
    (*b"cnr", *b"cnr", ""),
    (*b"cop", *b"cop", ""),
    (*b"cor", *b"cor", "kw"),
    (*b"cos", *b"cos", "co"),
    (*b"cpe", *b"cpe", ""),
    (*b"cpf", *b"cpf", ""),
    (*b"cpp", *b"cpp", ""),
    (*b"cre", *b"cre", "cr"),
    (*b"crh", *b"crh", ""),
    (*b"crp", *b"crp", ""),
    (*b"csb", *b"csb", ""),
    (*b"cus", *b"cus", ""),
    (*b"cze", *b"ces", "cs"),
    (*b"dak", *b"dak", ""),
    (*b"dan", *b"dan", "da"),
    (*b"dar", *b"dar", ""),
    (*b"day", *b"day", ""),
    (*b"del", *b"del", ""),
    (*b"den", *b"den", ""),
    (*b"dgr", *b"dgr", ""),
    (*b"din", *b"din", ""),
    (*b"div", *b"div", "dv"),
    (*b"doi", *b"doi", ""),
    (*b"dra", *b"dra", ""),
    (*b"dsb", *b"dsb", ""),
    (*b"dua", *b"dua", ""),
    (*b"dum", *b"dum", ""),
    (*b"dut", *b"nld", "nl"),
    (*b"dyu", *b"dyu", ""),
    (*b"dzo", *b"dzo", "dz"),
    (*b"efi", *b"efi", ""),
    (*b"egy", *b"egy", ""),
    (*b"eka", *b"eka", ""),
    (*b"elx", *b"elx", ""),
    (*b"eng", *b"eng", "en"),
    (*b"enm", *b"enm", ""),
    (*b"epo", *b"epo", "eo"),
    (*b"est", *b"est", "et"),
    (*b"ewe", *b"ewe", "ee"),
    (*b"ewo", *b"ewo", ""),
    (*b"fan", *b"fan", ""),
    (*b"fao", *b"fao", "fo"),
    (*b"fat", *b"fat", ""),
    (*b"fij", *b"fij", "fj"),
    (*b"fil", *b"fil", ""),
    (*b"fin", *b"fin", "fi"),
    (*b"fiu", *b"fiu", ""),
    (*b"fon", *b"fon", ""),
    (*b"fre", *b"fra", "fr"),
    (*b"frm", *b"frm", ""),
    (*b"fro", *b"fro", ""),
    (*b"frr", *b"frr", ""),
    (*b"frs", *b"frs", ""),
    (*b"fry", *b"fry", "fy"),
    (*b"ful", *b"ful", "ff"),
    (*b"fur", *b"fur", ""),
    (*b"gaa", *b"gaa", ""),
    (*b"gay", *b"gay", ""),
    (*b"gba", *b"gba", ""),
    (*b"gem", *b"gem", ""),
    (*b"geo", *b"kat", "ka"),
    (*b"ger", *b"deu", "de"),
    (*b"gez", *b"gez", ""),
    (*b"gil", *b"gil", ""),
    (*b"gla", *b"gla", "gd"),
    (*b"gle", *b"gle", "ga"),
    (*b"glg", *b"glg", "gl"),
    (*b"glv", *b"glv", "gv"),
    (*b"gmh", *b"gmh", ""),
    (*b"goh", *b"goh", ""),
    (*b"gon", *b"gon", ""),
    (*b"gor", *b"gor", ""),
    (*b"got", *b"got", ""),
    (*b"grb", *b"grb", ""),
    (*b"grc", *b"grc", ""),
    (*b"gre", *b"ell", "el"),
    (*b"grn", *b"grn", "gn"),
    (*b"gsw", *b"gsw", ""),
    (*b"guj", *b"guj", "gu"),
    (*b"gwi", *b"gwi", ""),
    (*b"hai", *b"hai", ""),
    (*b"hat", *b"hat", "ht"),
    (*b"hau", *b"hau", "ha"),
    (*b"haw", *b"haw", ""),
    (*b"heb", *b"heb", "he"),
    (*b"her", *b"her", "hz"),
    (*b"hil", *b"hil", ""),
    (*b"him", *b"him", ""),
    (*b"hin", *b"hin", "hi"),
    (*b"hit", *b"hit", ""),
    (*b"hmn", *b"hmn", ""),
    (*b"hmo", *b"hmo", "ho"),
    (*b"hrv", *b"hrv", "hr"),
    (*b"hsb", *b"hsb", ""),
    (*b"hun", *b"hun", "hu"),
    (*b"hup", *b"hup", ""),
    (*b"iba", *b"iba", ""),
    (*b"ibo", *b"ibo", "ig"),
    (*b"ice", *b"isl", "is"),
    (*b"ido", *b"ido", "io"),
    (*b"iii", *b"iii", "ii"),
    (*b"ijo", *b"ijo", ""),
    (*b"iku", *b"iku", "iu"),
    (*b"ile", *b"ile", "ie"),
    (*b"ilo", *b"ilo", ""),
    (*b"ina", *b"ina", "ia"),
    (*b"inc", *b"inc", ""),
    (*b"ind", *b"ind", "id"),
    (*b"ine", *b"ine", ""),
    (*b"inh", *b"inh", ""),
    (*b"ipk", *b"ipk", "ik"),
    (*b"ira", *b"ira", ""),
    (*b"iro", *b"iro", ""),
    (*b"ita", *b"ita", "it"),
    (*b"jav", *b"jav", "jv"),
    (*b"jbo", *b"jbo", ""),
    (*b"jpn", *b"jpn", "ja"),
    (*b"jpr", *b"jpr", ""),
    (*b"jrb", *b"jrb", ""),
    (*b"kaa", *b"kaa", ""),
    (*b"kab", *b"kab", ""),
    (*b"kac", *b"kac", ""),
    (*b"kal", *b"kal", "kl"),
    (*b"kam", *b"kam", ""),
    (*b"kan", *b"kan", "kn"),
    (*b"kar", *b"kar", ""),
    (*b"kas", *b"kas", "ks"),
    (*b"kau", *b"kau", "kr"),
    (*b"kaw", *b"kaw", ""),
    (*b"kaz", *b"kaz", "kk"),
    (*b"kbd", *b"kbd", ""),
    (*b"kha", *b"kha", ""),
    (*b"khi", *b"khi", ""),
    (*b"khm", *b"khm", "km"),
    (*b"kho", *b"kho", ""),
    (*b"kik", *b"kik", "ki"),
    (*b"kin", *b"kin", "rw"),
    (*b"kir", *b"kir", "ky"),
    (*b"kmb", *b"kmb", ""),
    (*b"kok", *b"kok", ""),
    (*b"kom", *b"kom", "kv"),
    (*b"kon", *b"kon", "kg"),
    (*b"kor", *b"kor", "ko"),
    (*b"kos", *b"kos", ""),
    (*b"kpe", *b"kpe", ""),
    (*b"krc", *b"krc", ""),
    (*b"krl", *b"krl", ""),
    (*b"kro", *b"kro", ""),
    (*b"kru", *b"kru", ""),
    (*b"kua", *b"kua", "kj"),
    (*b"kum", *b"kum", ""),
    (*b"kur", *b"kur", "ku"),
    (*b"kut", *b"kut", ""),
    (*b"lad", *b"lad", ""),
    (*b"lah", *b"lah", ""),
    (*b"lam", *b"lam", ""),
    (*b"lao", *b"lao", "lo"),
    (*b"lat", *b"lat", "la"),
    (*b"lav", *b"lav", "lv"),
    (*b"lez", *b"lez", ""),
    (*b"lim", *b"lim", "li"),
    (*b"lin", *b"lin", "ln"),
    (*b"lit", *b"lit", "lt"),
    (*b"lol", *b"lol", ""),
    (*b"loz", *b"loz", ""),
    (*b"ltz", *b"ltz", "lb"),
    (*b"lua", *b"lua", ""),
    (*b"lub", *b"lub", "lu"),
    (*b"lug", *b"lug", "lg"),
    (*b"lui", *b"lui", ""),
    (*b"lun", *b"lun", ""),
    (*b"luo", *b"luo", ""),
    (*b"lus", *b"lus", ""),
    (*b"mac", *b"mkd", "mk"),
    (*b"mad", *b"mad", ""),
    (*b"mag", *b"mag", ""),
    (*b"mah", *b"mah", "mh"),
    (*b"mai", *b"mai", ""),
    (*b"mak", *b"mak", ""),
    (*b"mal", *b"mal", "ml"),
    (*b"man", *b"man", ""),
    (*b"mao", *b"mri", "mi"),
    (*b"map", *b"map", ""),
    (*b"mar", *b"mar", "mr"),
    (*b"mas", *b"mas", ""),
    (*b"may", *b"msa", "ms"),
    (*b"mdf", *b"mdf", ""),
    (*b"mdr", *b"mdr", ""),
    (*b"men", *b"men", ""),
    (*b"mga", *b"mga", ""),
    (*b"mic", *b"mic", ""),
    (*b"min", *b"min", ""),
    (*b"mis", *b"mis", ""),
    (*b"mkh", *b"mkh", ""),
    (*b"mlg", *b"mlg", "mg"),
    (*b"mlt", *b"mlt", "mt"),
    (*b"mnc", *b"mnc", ""),
    (*b"mni", *b"mni", ""),
    (*b"mno", *b"mno", ""),
    (*b"moh", *b"moh", ""),
    (*b"mon", *b"mon", "mn"),
    (*b"mos", *b"mos", ""),
    (*b"mul", *b"mul", ""),
    (*b"mun", *b"mun", ""),
    (*b"mus", *b"mus", ""),
    (*b"mwl", *b"mwl", ""),
    (*b"mwr", *b"mwr", ""),
    (*b"myn", *b"myn", ""),
    (*b"myv", *b"myv", ""),
    (*b"nah", *b"nah", ""),
    (*b"nai", *b"nai", ""),
    (*b"nap", *b"nap", ""),
    (*b"nau", *b"nau", "na"),
    (*b"nav", *b"nav", "nv"),
    (*b"nbl", *b"nbl", "nr"),
    (*b"nde", *b"nde", "nd"),
    (*b"ndo", *b"ndo", "ng"),
    (*b"nds", *b"nds", ""),
    (*b"nep", *b"nep", "ne"),
    (*b"new", *b"new", ""),
    (*b"nia", *b"nia", ""),
    (*b"nic", *b"nic", ""),
    (*b"niu", *b"niu", ""),
    (*b"nno", *b"nno", "nn"),
    (*b"nob", *b"nob", "nb"),
    (*b"nog", *b"nog", ""),
    (*b"non", *b"non", ""),
    (*b"nor", *b"nor", "no"),
    (*b"nqo", *b"nqo", ""),
    (*b"nso", *b"nso", ""),
    (*b"nub", *b"nub", ""),
    (*b"nwc", *b"nwc", ""),
    (*b"nya", *b"nya", "ny"),
    (*b"nym", *b"nym", ""),
    (*b"nyn", *b"nyn", ""),
    (*b"nyo", *b"nyo", ""),
    (*b"nzi", *b"nzi", ""),
    (*b"oci", *b"oci", "oc"),
    (*b"oji", *b"oji", "oj"),
    (*b"ori", *b"ori", "or"),
    (*b"orm", *b"orm", "om"),
    (*b"osa", *b"osa", ""),
    (*b"oss", *b"oss", "os"),
    (*b"ota", *b"ota", ""),
    (*b"oto", *b"oto", ""),
    (*b"paa", *b"paa", ""),
    (*b"pag", *b"pag", ""),
    (*b"pal", *b"pal", ""),
    (*b"pam", *b"pam", ""),
    (*b"pan", *b"pan", "pa"),
    (*b"pap", *b"pap", ""),
    (*b"pau", *b"pau", ""),
    (*b"peo", *b"peo", ""),
    (*b"per", *b"fas", "fa"),
    (*b"phi", *b"phi", ""),
    (*b"phn", *b"phn", ""),
    (*b"pli", *b"pli", "pi"),
    (*b"pol", *b"pol", "pl"),
    (*b"pon", *b"pon", ""),
    (*b"por", *b"por", "pt"),
    (*b"pra", *b"pra", ""),
    (*b"pro", *b"pro", ""),
    (*b"pus", *b"pus", "ps"),
    (*b"que", *b"que", "qu"),
    (*b"raj", *b"raj", ""),
    (*b"rap", *b"rap", ""),
    (*b"rar", *b"rar", ""),
    (*b"roa", *b"roa", ""),
    (*b"roh", *b"roh", "rm"),
    (*b"rom", *b"rom", ""),
    (*b"rum", *b"ron", "ro"),
    (*b"run", *b"run", "rn"),
    (*b"rup", *b"rup", ""),
    (*b"rus", *b"rus", "ru"),
    (*b"sad", *b"sad", ""),
    (*b"sag", *b"sag", "sg"),
    (*b"sah", *b"sah", ""),
    (*b"sai", *b"sai", ""),
    (*b"sal", *b"sal", ""),
    (*b"sam", *b"sam", ""),
    (*b"san", *b"san", "sa"),
    (*b"sas", *b"sas", ""),
    (*b"sat", *b"sat", ""),
    (*b"scn", *b"scn", ""),
    (*b"sco", *b"sco", ""),
    (*b"sel", *b"sel", ""),
    (*b"sem", *b"sem", ""),
    (*b"sga", *b"sga", ""),
    (*b"sgn", *b"sgn", ""),
    (*b"shn", *b"shn", ""),
    (*b"sid", *b"sid", ""),
    (*b"sin", *b"sin", "si"),
    (*b"sio", *b"sio", ""),
    (*b"sit", *b"sit", ""),
    (*b"sla", *b"sla", ""),
    (*b"slo", *b"slk", "sk"),
    (*b"slv", *b"slv", "sl"),
    (*b"sma", *b"sma", ""),
    (*b"sme", *b"sme", "se"),
    (*b"smi", *b"smi", ""),
    (*b"smj", *b"smj", ""),
    (*b"smn", *b"smn", ""),
    (*b"smo", *b"smo", "sm"),
    (*b"sms", *b"sms", ""),
    (*b"sna", *b"sna", "sn"),
    (*b"snd", *b"snd", "sd"),
    (*b"snk", *b"snk", ""),
    (*b"sog", *b"sog", ""),
    (*b"som", *b"som", "so"),
    (*b"son", *b"son", ""),
    (*b"sot", *b"sot", "st"),
    (*b"spa", *b"spa", "es"),
    (*b"srd", *b"srd", "sc"),
    (*b"srn", *b"srn", ""),
    (*b"srp", *b"srp", "sr"),
    (*b"srr", *b"srr", ""),
    (*b"ssa", *b"ssa", ""),
    (*b"ssw", *b"ssw", "ss"),
    (*b"suk", *b"suk", ""),
    (*b"sun", *b"sun", "su"),
    (*b"sus", *b"sus", ""),
    (*b"sux", *b"sux", ""),
    (*b"swa", *b"swa", "sw"),
    (*b"swe", *b"swe", "sv"),
    (*b"syc", *b"syc", ""),
    (*b"syr", *b"syr", ""),
    (*b"tah", *b"tah", "ty"),
    (*b"tai", *b"tai", ""),
    (*b"tam", *b"tam", "ta"),
    (*b"tat", *b"tat", "tt"),
    (*b"tel", *b"tel", "te"),
    (*b"tem", *b"tem", ""),
    (*b"ter", *b"ter", ""),
    (*b"tet", *b"tet", ""),
    (*b"tgk", *b"tgk", "tg"),
    (*b"tgl", *b"tgl", "tl"),
    (*b"tha", *b"tha", "th"),
    (*b"tib", *b"bod", "bo"),
    (*b"tig", *b"tig", ""),
    (*b"tir", *b"tir", "ti"),
    (*b"tiv", *b"tiv", ""),
    (*b"tkl", *b"tkl", ""),
    (*b"tlh", *b"tlh", ""),
    (*b"tli", *b"tli", ""),
    (*b"tmh", *b"tmh", ""),
    (*b"tog", *b"tog", ""),
    (*b"ton", *b"ton", "to"),
    (*b"tpi", *b"tpi", ""),
    (*b"tsi", *b"tsi", ""),
    (*b"tsn", *b"tsn", "tn"),
    (*b"tso", *b"tso", "ts"),
    (*b"tuk", *b"tuk", "tk"),
    (*b"tum", *b"tum", ""),
    (*b"tup", *b"tup", ""),
    (*b"tur", *b"tur", "tr"),
    (*b"tut", *b"tut", ""),
    (*b"tvl", *b"tvl", ""),
    (*b"twi", *b"twi", "tw"),
    (*b"tyv", *b"tyv", ""),
    (*b"udm", *b"udm", ""),
    (*b"uga", *b"uga", ""),
    (*b"uig", *b"uig", "ug"),
    (*b"ukr", *b"ukr", "uk"),
    (*b"umb", *b"umb", ""),
    (*b"und", *b"und", ""),
    (*b"urd", *b"urd", "ur"),
    (*b"uzb", *b"uzb", "uz"),
    (*b"vai", *b"vai", ""),
    (*b"ven", *b"ven", "ve"),
    (*b"vie", *b"vie", "vi"),
    (*b"vol", *b"vol", "vo"),
    (*b"vot", *b"vot", ""),
    (*b"wak", *b"wak", ""),
    (*b"wal", *b"wal", ""),
    (*b"war", *b"war", ""),
    (*b"was", *b"was", ""),
    (*b"wel", *b"cym", "cy"),
    (*b"wen", *b"wen", ""),
    (*b"wln", *b"wln", "wa"),
    (*b"wol", *b"wol", "wo"),
    (*b"xal", *b"xal", ""),
    (*b"xho", *b"xho", "xh"),
    (*b"yao", *b"yao", ""),
    (*b"yap", *b"yap", ""),
    (*b"yid", *b"yid", "yi"),
    (*b"yor", *b"yor", "yo"),
    (*b"ypk", *b"ypk", ""),
    (*b"zap", *b"zap", ""),
    (*b"zbl", *b"zbl", ""),
    (*b"zen", *b"zen", ""),
    (*b"zgh", *b"zgh", ""),
    (*b"zha", *b"zha", "za"),
    (*b"znd", *b"znd", ""),
    (*b"zul", *b"zul", "zu"),
    (*b"zun", *b"zun", ""),
    (*b"zxx", *b"zxx", ""),
    (*b"zza", *b"zza", ""),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_sorted() {
        assert!(LANGUAGES.is_sorted_by(|a, b| a.0 < b.0));
    }

    #[test]
    fn maps_codes() {
        assert_eq!(bibliographic("deu"), Some("ger"));
        assert_eq!(bibliographic("fra"), Some("fre"));
        assert_eq!(bibliographic("eng"), Some("eng"));
        assert_eq!(bibliographic("und"), Some("und"));
        assert_eq!(bibliographic("xyz"), None);
        assert_eq!(bcp47("eng").as_deref(), Some("en"));
        assert_eq!(bcp47("ger").as_deref(), Some("de"));
        assert_eq!(bcp47("deu").as_deref(), Some("de"));
        assert_eq!(bcp47("haw").as_deref(), Some("haw"));
        assert_eq!(bcp47("und"), None);
        assert_eq!(bcp47("qaa").as_deref(), Some("qaa"));
        assert_eq!(normalize_bcp47("pt-br").as_deref(), Some("pt-BR"));
        assert_eq!(normalize_bcp47("zh-hant-tw").as_deref(), Some("zh-Hant-TW"));
        assert_eq!(normalize_bcp47("eng").as_deref(), Some("en"));
        assert_eq!(normalize_bcp47("und"), None);
    }
}
