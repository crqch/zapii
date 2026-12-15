use crate::study::plans::{CourseCategory, SpecialtyTag, ThematicTag};

#[derive(Debug, Clone, Default)]
pub struct CourseClassification {
    pub category: Option<CourseCategory>,
    pub thematic_tags: Vec<ThematicTag>,
    pub specialty_tags: Vec<SpecialtyTag>,
    pub is_team_work: bool,
    pub is_english: bool,
    pub mandatory_id: Option<&'static str>,
}

pub fn normalize_polish(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = true;
    for ch in raw.chars() {
        let mapped = match ch {
            'ą' | 'Ą' => 'a',
            'ć' | 'Ć' => 'c',
            'ę' | 'Ę' => 'e',
            'ł' | 'Ł' => 'l',
            'ń' | 'Ń' => 'n',
            'ó' | 'Ó' => 'o',
            'ś' | 'Ś' => 's',
            'ź' | 'Ź' | 'ż' | 'Ż' => 'z',
            other => other.to_ascii_lowercase(),
        };
        if mapped.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(mapped);
            prev_space = false;
        }
    }
    out.trim().to_string()
}

pub fn classify_course_type(raw: Option<&str>, name: &str) -> CourseCategory {
    let norm_type = raw.map(normalize_polish).unwrap_or_default();
    let norm_name = normalize_polish(name);

    if norm_type.contains("obowiazkowy 1") || norm_type == "o1" {
        return CourseCategory::O1;
    }
    if norm_type.contains("obowiazkowy 2") || norm_type == "o2" {
        return CourseCategory::O2;
    }
    if norm_type.contains("obowiazkowy 3") || norm_type == "o3" {
        return CourseCategory::O3;
    }
    if norm_type == "obowiazkowy" {
        if let Some(mid) = match_mandatory_course(name) {
            return match mid {
                "analiza_matematyczna" | "logika" | "algebra" | "metody_programowania" => {
                    CourseCategory::O1
                }
                "jfizo" => CourseCategory::O3,
                _ => CourseCategory::O2,
            };
        }
        return CourseCategory::O1;
    }

    if norm_type.contains("informatyczny 1") || norm_type == "i1" {
        return CourseCategory::I1;
    }
    if norm_type.contains("informatyczny inz") || norm_type == "iinz" {
        return CourseCategory::IInz;
    }
    if norm_type.starts_with("i2") || norm_type.contains("informatyczny 2") {
        return CourseCategory::I2;
    }
    if norm_type == "informatyczny" {
        return CourseCategory::I1;
    }

    if norm_type.starts_with("k1") || norm_type.contains("kurs podstawowy") {
        return CourseCategory::K1;
    }
    if norm_type.contains("kurs inzynierski") || norm_type == "kinz" {
        return CourseCategory::KInz;
    }
    if norm_type.starts_with("k2") || norm_type.contains("kurs zaawansowany") {
        return CourseCategory::K2;
    }

    if norm_type.contains("proseminarium") || norm_type == "ps" {
        return CourseCategory::Proseminar;
    }
    if norm_type.contains("seminarium") || norm_type == "s" {
        return CourseCategory::Seminar;
    }
    if norm_type.contains("projekt") || norm_type == "p" {
        return CourseCategory::Project;
    }
    if norm_type.contains("humanistyczno") || norm_type == "hs" {
        return CourseCategory::HumanitiesSocial;
    }
    if norm_type.contains("matematyczny") || norm_name.starts_with("[im]") {
        return CourseCategory::Math;
    }
    if norm_type.contains("nieinformatyczny") {
        return CourseCategory::NonCs;
    }
    if norm_type.contains("praktyk") {
        return CourseCategory::Internship;
    }
    if norm_type.contains("lektorat") || norm_type.contains("jezyk obcy") {
        return CourseCategory::Language;
    }
    if norm_type.contains("dyplom") || norm_type.contains("praca dyplomowa") {
        return CourseCategory::DiplomaThesis;
    }
    if norm_type.contains("publikacj") {
        return CourseCategory::Publication;
    }
    if norm_type.contains("inne") {
        return CourseCategory::Other;
    }

    // Fallback heuristics when course_type is missing.
    if let Some(mid) = match_mandatory_course(name) {
        return match mid {
            "analiza_matematyczna" | "logika" | "algebra" | "metody_programowania" => {
                CourseCategory::O1
            }
            "jfizo" => CourseCategory::O3,
            _ => CourseCategory::O2,
        };
    }
    if norm_name.starts_with("proseminarium") {
        return CourseCategory::Proseminar;
    }
    if norm_name.starts_with("seminarium") || norm_name.starts_with("seminar:") {
        return CourseCategory::Seminar;
    }
    if norm_name.starts_with("projekt:") || norm_name.starts_with("projekt ") {
        return CourseCategory::Project;
    }
    CourseCategory::Other
}

pub fn match_mandatory_course(name: &str) -> Option<&'static str> {
    let mut n = normalize_polish(name);
    if let Some(rest) = n.strip_prefix("[im]") {
        n = rest.trim().to_string();
    }

    if n == "analiza matematyczna"
        || n == "analiza matematyczna 1"
        || n == "analiza matematyczna i"
        || n.starts_with("analiza matematyczna (")
    {
        return Some("analiza_matematyczna");
    }
    if n.starts_with("logika dla informatyk") {
        return Some("logika");
    }
    if n == "algebra"
        || n == "algebra 1"
        || n == "algebra 1r"
        || n == "algebra liniowa 1"
        || n == "algebra liniowa 1r"
        || n.starts_with("algebra (")
    {
        return Some("algebra");
    }
    if n.starts_with("metody programowania") {
        return Some("metody_programowania");
    }
    if n.starts_with("analiza numeryczna") {
        return Some("analiza_numeryczna");
    }
    if n.starts_with("matematyka dyskretna") {
        return Some("matematyka_dyskretna");
    }
    if n.starts_with("algorytmy i struktury danych") {
        return Some("aisd");
    }
    if n.starts_with("jezyki formalne i zlozonosc obliczeniowa") {
        return Some("jfizo");
    }
    None
}

fn extract_tag_candidates(raw: &str) -> Vec<String> {
    let n = normalize_polish(raw);
    let mut out = Vec::new();
    if !n.is_empty() {
        out.push(n.clone());
    }
    if let (Some(open), Some(close)) = (n.find('('), n.rfind(')')) {
        if open < close {
            let prefix = n[..open].trim();
            if !prefix.is_empty() {
                out.push(prefix.to_string());
            }
            let inner = n[open + 1..close].trim();
            if !inner.is_empty() {
                out.push(inner.to_string());
            }
        }
    }
    for delim in [" - ", " – ", ": "] {
        if let Some((l, r)) = n.split_once(delim) {
            let lt = l.trim();
            let rt = r.trim();
            if !lt.is_empty() {
                out.push(lt.to_string());
            }
            if !rt.is_empty() {
                out.push(rt.to_string());
            }
        }
    }
    out
}

pub fn parse_thematic_tag(raw: &str) -> Option<ThematicTag> {
    for candidate in extract_tag_candidates(raw) {
        let matched = match candidate.as_str() {
            "rpis" | "rachunek prawdopodobienstwa i statystyka" => Some(ThematicTag::RPiS),
            "io" | "inzynieria oprogramowania" => Some(ThematicTag::IO),
            "pipo"
            | "projektowanie i programowanie obiektowe"
            | "programowanie i projektowanie obiektowe" => Some(ThematicTag::PiPO),
            "ask" | "architektury systemow komputerowych" => Some(ThematicTag::ASK),
            "so" | "systemy operacyjne" => Some(ThematicTag::SO),
            "sk" | "sieci komputerowe" => Some(ThematicTag::SK),
            "bd" | "bazy danych" => Some(ThematicTag::BD),
            "owi" | "ochrona wlasnosci intelektualnej" => Some(ThematicTag::OWI),
            "e" | "ekonomia" => Some(ThematicTag::E),
            _ => None,
        };
        if matched.is_some() {
            return matched;
        }
    }
    None
}

pub fn parse_specialty_tag(raw: &str) -> Option<SpecialtyTag> {
    for candidate in extract_tag_candidates(raw) {
        let matched = match candidate.as_str() {
            "az" | "algorytmika i zlozonosc obliczeniowa" => Some(SpecialtyTag::AZ),
            "sy" | "systemy sieciowe i komputerowe" => Some(SpecialtyTag::SY),
            "pd" | "przetwarzanie danych" => Some(SpecialtyTag::PD),
            "ng" | "metody numeryczne i grafika komputerowa" => Some(SpecialtyTag::NG),
            "jp" | "jezyki programowania i logika" => Some(SpecialtyTag::JP),
            _ => None,
        };
        if matched.is_some() {
            return matched;
        }
    }
    None
}

pub fn is_team_work_tag(raw: &str) -> bool {
    extract_tag_candidates(raw).iter().any(|candidate| {
        matches!(
            candidate.as_str(),
            "pz" | "praca zespolowa" | "praca-zespolowa" | "teamwork" | "team work" | "team_work"
        )
    })
}

pub fn is_english_language(raw: Option<&str>) -> bool {
    let Some(r) = raw else {
        return false;
    };
    let n = normalize_polish(r);
    n.contains("angielsk") || n.contains("english") || n == "en"
}

pub fn classify_course(
    name: &str,
    course_type: Option<&str>,
    tags: &[String],
    language: Option<&str>,
) -> CourseClassification {
    let category = classify_course_type(course_type, name);
    let mut thematic_tags = Vec::new();
    let mut specialty_tags = Vec::new();
    let mut is_team_work = false;

    for t in tags {
        if let Some(tt) = parse_thematic_tag(t) {
            if !thematic_tags.contains(&tt) {
                thematic_tags.push(tt);
            }
        }
        if let Some(st) = parse_specialty_tag(t) {
            if !specialty_tags.contains(&st) {
                specialty_tags.push(st);
            }
        }
        if is_team_work_tag(t) {
            is_team_work = true;
        }
    }

    CourseClassification {
        category: Some(category),
        thematic_tags,
        specialty_tags,
        is_team_work,
        is_english: is_english_language(language),
        mandatory_id: match_mandatory_course(name),
    }
}

pub fn parse_manual_category(raw: &str) -> Option<(CourseCategory, bool /* team_work */)> {
    let n = normalize_polish(raw);
    match n.as_str() {
        "o1" => Some((CourseCategory::O1, false)),
        "o2" => Some((CourseCategory::O2, false)),
        "o3" => Some((CourseCategory::O3, false)),
        "i1" => Some((CourseCategory::I1, false)),
        "iinz" | "i-inz" => Some((CourseCategory::IInz, false)),
        "i2" => Some((CourseCategory::I2, false)),
        "k1" => Some((CourseCategory::K1, false)),
        "kinz" | "k-inz" => Some((CourseCategory::KInz, false)),
        "k2" => Some((CourseCategory::K2, false)),
        "ps" | "proseminarium" | "proseminar" => Some((CourseCategory::Proseminar, false)),
        "s" | "seminarium" | "seminar" => Some((CourseCategory::Seminar, false)),
        "p" | "project" | "projekt" => Some((CourseCategory::Project, false)),
        "team-project" | "team_project" | "projekt-zespolowy" | "zespolowy" => {
            Some((CourseCategory::Project, true))
        }
        "team-work" | "team_work" | "praca-zespolowa" => Some((CourseCategory::Other, true)),
        "hs" | "humanities" | "humanistyczno-spoleczny" => {
            Some((CourseCategory::HumanitiesSocial, false))
        }
        "math" | "im" | "matematyczny" => Some((CourseCategory::Math, false)),
        "non-cs" | "non_cs" | "nieinformatyczny" => Some((CourseCategory::NonCs, false)),
        "internship" | "praktyka" | "praktyki" => Some((CourseCategory::Internship, false)),
        "language" | "lektorat" | "english" | "angielski" | "b2" => {
            Some((CourseCategory::Language, false))
        }
        "thesis" | "diploma" | "dyplom" | "praca-dyplomowa" => {
            Some((CourseCategory::DiplomaThesis, false))
        }
        "publication" | "publikacja" => Some((CourseCategory::Publication, false)),
        "other" | "inne" => Some((CourseCategory::Other, false)),
        _ => None,
    }
}
