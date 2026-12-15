use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StudyPlanId {
    InfInz2024,
    InfLic2022,
    InfInz2019,
    InfLic2019,
    InfMgr2024,
}

impl StudyPlanId {
    pub const fn all() -> [Self; 5] {
        [
            Self::InfInz2024,
            Self::InfLic2022,
            Self::InfInz2019,
            Self::InfLic2019,
            Self::InfMgr2024,
        ]
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InfInz2024 => "inf-inz-2024",
            Self::InfLic2022 => "inf-lic-2022",
            Self::InfInz2019 => "inf-inz-2019",
            Self::InfLic2019 => "inf-lic-2019",
            Self::InfMgr2024 => "inf-mgr-2024",
        }
    }

    pub const fn i18n_name_key(self) -> &'static str {
        match self {
            Self::InfInz2024 => "study.plan_inf_inz_2024",
            Self::InfLic2022 => "study.plan_inf_lic_2022",
            Self::InfInz2019 => "study.plan_inf_inz_2019",
            Self::InfLic2019 => "study.plan_inf_lic_2019",
            Self::InfMgr2024 => "study.plan_inf_mgr_2024",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let norm = raw.trim().to_ascii_lowercase().replace('_', "-");
        match norm.as_str() {
            "inf-inz-2024" | "inf-inz-2022" | "inz-2024" | "inz" | "inzynier" | "inżynier"
            | "engineer" => Some(Self::InfInz2024),
            "inf-lic-2022" | "inf-lic-2024" | "lic-2022" | "lic" | "licencjat" | "bachelor" => {
                Some(Self::InfLic2022)
            }
            "inf-inz-2019" | "inz-2019" => Some(Self::InfInz2019),
            "inf-lic-2019" | "lic-2019" => Some(Self::InfLic2019),
            "inf-mgr-2024" | "inf-mgr-2022" | "mgr-2024" | "mgr" | "magister" | "master" | "ii" => {
                Some(Self::InfMgr2024)
            }
            _ => None,
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::InfInz2024 => Self::InfLic2022,
            Self::InfLic2022 => Self::InfInz2019,
            Self::InfInz2019 => Self::InfLic2019,
            Self::InfLic2019 => Self::InfMgr2024,
            Self::InfMgr2024 => Self::InfInz2024,
        }
    }

    pub const fn is_first_cycle(self) -> bool {
        !matches!(self, Self::InfMgr2024)
    }

    pub const fn is_engineer(self) -> bool {
        matches!(self, Self::InfInz2024 | Self::InfInz2019)
    }

    pub fn detect_from_program(program: Option<&str>) -> (Self, bool) {
        let Some(raw) = program else {
            return (Self::InfInz2024, false);
        };
        let lower = raw.to_ascii_lowercase();
        if lower.contains("ii st")
            || lower.contains("drugiego")
            || lower.contains("magist")
            || lower.contains("master")
            || lower.contains("mgr")
            || lower.contains("2 st")
        {
            return (Self::InfMgr2024, true);
        }
        if lower.contains("licenc") || lower.contains("bachelor") {
            return (Self::InfLic2022, true);
        }
        if lower.contains("inż") || lower.contains("inz") || lower.contains("engineer") {
            return (Self::InfInz2024, true);
        }
        if lower.contains("informatyka") {
            return (Self::InfInz2024, false);
        }
        (Self::InfInz2024, false)
    }

    pub fn spec(self) -> StudyPlanSpec {
        match self {
            Self::InfInz2024 => StudyPlanSpec {
                id: self,
                total_ects_required: 210,
                final_semester_ects: 200,
                diploma_ects: 10,
                semesters_count: 7,
                allowable_deficit: 10,
                mandatory_courses: first_cycle_mandatory(),
                hs_cap: 6,
                internship_cap: Some(6),
                language_cap: 12,
                publication_cap: Some(3),
                min_i_ects: Some(66),
                min_iinz_ects: Some(12),
                min_kinz_ects: Some(10),
                min_oikp_ects: Some(170),
                requires_project: true,
                requires_team_project: true,
                requires_team_work_tag: false,
                min_thematic_pool_ects: Some(28),
                min_proseminars: Some(1),
                min_internship_ects: Some(4),
                min_hs_ects: 5,
                min_owi_ects: Some(1),
                min_e_ects: Some(2),
                min_i2_ects: None,
                min_az_ects: None,
                min_sy_pd_ng_ects: None,
                min_same_specialty_ects: None,
                min_seminars_ects: None,
                requires_english_course: false,
            },
            Self::InfLic2022 => StudyPlanSpec {
                id: self,
                total_ects_required: 180,
                final_semester_ects: 170,
                diploma_ects: 10,
                semesters_count: 6,
                allowable_deficit: 10,
                mandatory_courses: first_cycle_mandatory(),
                hs_cap: 6,
                internship_cap: Some(6),
                language_cap: 12,
                publication_cap: Some(3),
                min_i_ects: Some(54),
                min_iinz_ects: None,
                min_kinz_ects: None,
                min_oikp_ects: Some(140),
                requires_project: true,
                requires_team_project: false,
                requires_team_work_tag: false,
                min_thematic_pool_ects: Some(28),
                min_proseminars: Some(1),
                min_internship_ects: Some(3),
                min_hs_ects: 5,
                min_owi_ects: Some(1),
                min_e_ects: None,
                min_i2_ects: None,
                min_az_ects: None,
                min_sy_pd_ng_ects: None,
                min_same_specialty_ects: None,
                min_seminars_ects: None,
                requires_english_course: false,
            },
            Self::InfInz2019 => {
                let mut s = Self::InfInz2024.spec();
                s.id = self;
                s.requires_team_work_tag = true;
                s
            }
            Self::InfLic2019 => {
                let mut s = Self::InfLic2022.spec();
                s.id = self;
                s.requires_team_work_tag = true;
                s
            }
            Self::InfMgr2024 => StudyPlanSpec {
                id: self,
                total_ects_required: 90,
                final_semester_ects: 70,
                diploma_ects: 20,
                semesters_count: 3,
                allowable_deficit: 0,
                mandatory_courses: vec![MandatoryCourseSpec {
                    id: "jfizo",
                    title_pl: "Języki formalne i złożoność obliczeniowa",
                    title_en: "Formal Languages and Computational Complexity",
                    recommended_semester: 1,
                    expected_ects: 9,
                }],
                hs_cap: 6,
                internship_cap: None,
                language_cap: 4,
                publication_cap: None,
                min_i_ects: None,
                min_iinz_ects: None,
                min_kinz_ects: None,
                min_oikp_ects: None,
                requires_project: false,
                requires_team_project: false,
                requires_team_work_tag: false,
                min_thematic_pool_ects: None,
                min_proseminars: None,
                min_internship_ects: None,
                min_hs_ects: 5,
                min_owi_ects: None,
                min_e_ects: None,
                min_i2_ects: Some(36),
                min_az_ects: Some(12),
                min_sy_pd_ng_ects: Some(12),
                min_same_specialty_ects: Some(15),
                min_seminars_ects: Some(6),
                requires_english_course: true,
            },
        }
    }
}

fn first_cycle_mandatory() -> Vec<MandatoryCourseSpec> {
    vec![
        MandatoryCourseSpec {
            id: "analiza_matematyczna",
            title_pl: "Analiza matematyczna",
            title_en: "Mathematical Analysis",
            recommended_semester: 1,
            expected_ects: 10,
        },
        MandatoryCourseSpec {
            id: "logika",
            title_pl: "Logika dla informatyków",
            title_en: "Logic for Computer Science",
            recommended_semester: 1,
            expected_ects: 8,
        },
        MandatoryCourseSpec {
            id: "algebra",
            title_pl: "Algebra",
            title_en: "Algebra",
            recommended_semester: 2,
            expected_ects: 8,
        },
        MandatoryCourseSpec {
            id: "metody_programowania",
            title_pl: "Metody programowania",
            title_en: "Programming Methodology",
            recommended_semester: 2,
            expected_ects: 9,
        },
        MandatoryCourseSpec {
            id: "analiza_numeryczna",
            title_pl: "Analiza numeryczna",
            title_en: "Numerical Analysis",
            recommended_semester: 3,
            expected_ects: 8,
        },
        MandatoryCourseSpec {
            id: "matematyka_dyskretna",
            title_pl: "Matematyka dyskretna (L)",
            title_en: "Discrete Mathematics (L)",
            recommended_semester: 3,
            expected_ects: 8,
        },
        MandatoryCourseSpec {
            id: "aisd",
            title_pl: "Algorytmy i struktury danych (L)",
            title_en: "Algorithms and Data Structures (L)",
            recommended_semester: 4,
            expected_ects: 12,
        },
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CourseCategory {
    O1,
    O2,
    O3,
    I1,
    IInz,
    I2,
    K1,
    KInz,
    K2,
    Proseminar,
    Seminar,
    Project,
    HumanitiesSocial,
    Math,
    NonCs,
    Internship,
    Language,
    DiplomaThesis,
    Publication,
    Other,
}

impl CourseCategory {
    pub const fn short_code(self) -> &'static str {
        match self {
            Self::O1 => "O1",
            Self::O2 => "O2",
            Self::O3 => "O3",
            Self::I1 => "I1",
            Self::IInz => "Iinż",
            Self::I2 => "I2",
            Self::K1 => "K1",
            Self::KInz => "Kinż",
            Self::K2 => "K2",
            Self::Proseminar => "PS",
            Self::Seminar => "S",
            Self::Project => "P",
            Self::HumanitiesSocial => "HS",
            Self::Math => "IM",
            Self::NonCs => "N",
            Self::Internship => "Prak",
            Self::Language => "Lek",
            Self::DiplomaThesis => "Dypl",
            Self::Publication => "Publ",
            Self::Other => "Inne",
        }
    }

    pub const fn is_o(self) -> bool {
        matches!(self, Self::O1 | Self::O2 | Self::O3)
    }

    pub const fn is_i(self) -> bool {
        matches!(self, Self::I1 | Self::IInz | Self::I2)
    }

    pub const fn is_k(self) -> bool {
        matches!(self, Self::K1 | Self::KInz | Self::K2)
    }

    pub const fn is_oikp(self) -> bool {
        self.is_o() || self.is_i() || self.is_k() || matches!(self, Self::Project)
    }

    pub const fn is_thematic_eligible_first_cycle(self) -> bool {
        matches!(self, Self::I1 | Self::IInz | Self::K1 | Self::KInz)
    }

    pub const fn needs_dean_consent_first_cycle(self) -> bool {
        matches!(self, Self::I2 | Self::K2 | Self::Seminar | Self::O3)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ThematicTag {
    RPiS,
    IO,
    PiPO,
    ASK,
    SO,
    SK,
    BD,
    OWI,
    E,
}

impl ThematicTag {
    pub const fn core_seven() -> [Self; 7] {
        [
            Self::RPiS,
            Self::IO,
            Self::PiPO,
            Self::ASK,
            Self::SO,
            Self::SK,
            Self::BD,
        ]
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::RPiS => "RPiS",
            Self::IO => "IO",
            Self::PiPO => "PiPO",
            Self::ASK => "ASK",
            Self::SO => "SO",
            Self::SK => "SK",
            Self::BD => "BD",
            Self::OWI => "OWI",
            Self::E => "E",
        }
    }

    pub const fn label_pl(self) -> &'static str {
        match self {
            Self::RPiS => "Rachunek prawdopodobieństwa i statystyka",
            Self::IO => "Inżynieria oprogramowania",
            Self::PiPO => "Projektowanie i programowanie obiektowe",
            Self::ASK => "Architektury systemów komputerowych",
            Self::SO => "Systemy operacyjne",
            Self::SK => "Sieci komputerowe",
            Self::BD => "Bazy danych",
            Self::OWI => "Ochrona własności intelektualnej",
            Self::E => "Ekonomia",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SpecialtyTag {
    AZ,
    SY,
    PD,
    NG,
    JP,
}

impl SpecialtyTag {
    pub const fn all() -> [Self; 5] {
        [Self::AZ, Self::SY, Self::PD, Self::NG, Self::JP]
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::AZ => "AZ",
            Self::SY => "SY",
            Self::PD => "PD",
            Self::NG => "NG",
            Self::JP => "JP",
        }
    }

    pub const fn label_pl(self) -> &'static str {
        match self {
            Self::AZ => "Algorytmika i złożoność obliczeniowa",
            Self::SY => "Systemy sieciowe i komputerowe",
            Self::PD => "Przetwarzanie danych",
            Self::NG => "Metody numeryczne i grafika komputerowa",
            Self::JP => "Języki programowania i logika",
        }
    }
}

#[derive(Debug, Clone)]
pub struct MandatoryCourseSpec {
    pub id: &'static str,
    pub title_pl: &'static str,
    pub title_en: &'static str,
    pub recommended_semester: u8,
    pub expected_ects: i32,
}

#[derive(Debug, Clone)]
pub struct StudyPlanSpec {
    pub id: StudyPlanId,
    pub total_ects_required: i32,
    pub final_semester_ects: i32,
    pub diploma_ects: i32,
    pub semesters_count: u8,
    pub allowable_deficit: i32,
    pub mandatory_courses: Vec<MandatoryCourseSpec>,
    pub hs_cap: i32,
    pub internship_cap: Option<i32>,
    pub language_cap: i32,
    pub publication_cap: Option<i32>,
    pub min_i_ects: Option<i32>,
    pub min_iinz_ects: Option<i32>,
    pub min_kinz_ects: Option<i32>,
    pub min_oikp_ects: Option<i32>,
    pub requires_project: bool,
    pub requires_team_project: bool,
    pub requires_team_work_tag: bool,
    pub min_thematic_pool_ects: Option<i32>,
    pub min_proseminars: Option<usize>,
    pub min_internship_ects: Option<i32>,
    pub min_hs_ects: i32,
    pub min_owi_ects: Option<i32>,
    pub min_e_ects: Option<i32>,
    pub min_i2_ects: Option<i32>,
    pub min_az_ects: Option<i32>,
    pub min_sy_pd_ng_ects: Option<i32>,
    pub min_same_specialty_ects: Option<i32>,
    pub min_seminars_ects: Option<i32>,
    pub requires_english_course: bool,
}

impl StudyPlanSpec {
    pub fn semester_target(&self, sem: u8) -> i32 {
        if sem == 0 {
            return 0;
        }
        if sem >= self.semesters_count {
            return self.final_semester_ects;
        }
        if self.id == StudyPlanId::InfInz2019 && sem == 6 {
            return 180;
        }
        i32::from(sem) * 30
    }
}
