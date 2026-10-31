//! Company directory, employees, and provenance-labelled measurement records.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeasurementBasis {
    Actual,
    Budgeted,
    Projected,
    Quote,
}

impl MeasurementBasis {
    pub fn as_str(self) -> &'static str {
        match self {
            MeasurementBasis::Actual => "actual",
            MeasurementBasis::Budgeted => "budgeted",
            MeasurementBasis::Projected => "projected",
            MeasurementBasis::Quote => "quote",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_lowercase().as_str() {
            "actual" => MeasurementBasis::Actual,
            "budgeted" => MeasurementBasis::Budgeted,
            "projected" => MeasurementBasis::Projected,
            "quote" => MeasurementBasis::Quote,
            _ => return None,
        })
    }
}

pub fn is_actual(basis: MeasurementBasis) -> bool {
    basis == MeasurementBasis::Actual
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize)]
pub struct CompanyRow {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub charter: String,
    pub state: String,
    pub owner_id: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub archived_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize)]
pub struct CompanyEmployeeRow {
    pub id: String,
    pub company_id: String,
    pub bot_id: String,
    pub department_id: Option<String>,
    pub role: String,
    pub state: String,
    pub hired_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
pub struct CompanyFigureRow {
    pub id: String,
    pub company_id: String,
    pub metric: String,
    pub basis: String,
    pub value: i64,
    pub unit: String,
    pub recorded_by: String,
    pub recorded_at: String,
}

pub fn slugify(name: &str) -> String {
    let slug: String = name
        .trim()
        .chars()
        .map(|character| {
            if character.is_alphanumeric() {
                character.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        "company".to_string()
    } else {
        slug
    }
}
