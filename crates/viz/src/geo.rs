//! Country name / ISO 3166-1 alpha-3 resolution for choropleth maps and field-kind detection.
//!
//! A small static table (no new dependencies): every ISO3 code with its common English names and
//! aliases. Lookups are case-, accent-, punctuation- and whitespace-insensitive.

use std::collections::BTreeMap;
use std::sync::OnceLock;

/// `(ISO3, &[names and aliases])`. The ISO3 code itself always matches.
pub const COUNTRIES: &[(&str, &[&str])] = &[
    ("AFG", &["Afghanistan"]),
    ("ALB", &["Albania"]),
    ("DZA", &["Algeria"]),
    ("AND", &["Andorra"]),
    ("AGO", &["Angola"]),
    ("ATG", &["Antigua and Barbuda", "Antigua & Barbuda"]),
    ("ARG", &["Argentina"]),
    ("ARM", &["Armenia"]),
    ("AUS", &["Australia"]),
    ("AUT", &["Austria"]),
    ("AZE", &["Azerbaijan"]),
    ("BHS", &["Bahamas", "The Bahamas", "Bahamas, The"]),
    ("BHR", &["Bahrain"]),
    ("BGD", &["Bangladesh"]),
    ("BRB", &["Barbados"]),
    ("BLR", &["Belarus", "Byelorussia"]),
    ("BEL", &["Belgium"]),
    ("BLZ", &["Belize"]),
    ("BEN", &["Benin"]),
    ("BTN", &["Bhutan"]),
    (
        "BOL",
        &[
            "Bolivia",
            "Bolivia (Plurinational State of)",
            "Plurinational State of Bolivia",
        ],
    ),
    (
        "BIH",
        &[
            "Bosnia and Herzegovina",
            "Bosnia & Herzegovina",
            "Bosnia",
            "Bosnia-Herzegovina",
        ],
    ),
    ("BWA", &["Botswana"]),
    ("BRA", &["Brazil", "Brasil"]),
    ("BRN", &["Brunei", "Brunei Darussalam"]),
    ("BGR", &["Bulgaria"]),
    ("BFA", &["Burkina Faso"]),
    ("BDI", &["Burundi"]),
    ("CPV", &["Cabo Verde", "Cape Verde"]),
    ("KHM", &["Cambodia"]),
    ("CMR", &["Cameroon"]),
    ("CAN", &["Canada"]),
    ("CAF", &["Central African Republic", "Central African Rep"]),
    ("TCD", &["Chad"]),
    ("CHL", &["Chile"]),
    (
        "CHN",
        &[
            "China",
            "People's Republic of China",
            "PRC",
            "Mainland China",
        ],
    ),
    ("COL", &["Colombia"]),
    ("COM", &["Comoros"]),
    (
        "COG",
        &[
            "Congo",
            "Republic of the Congo",
            "Congo, Rep.",
            "Congo-Brazzaville",
            "Congo Republic",
        ],
    ),
    (
        "COD",
        &[
            "Democratic Republic of the Congo",
            "DR Congo",
            "DRC",
            "Congo, Dem. Rep.",
            "Congo (Kinshasa)",
            "Congo-Kinshasa",
            "Dem. Rep. Congo",
            "Zaire",
        ],
    ),
    ("CRI", &["Costa Rica"]),
    ("CIV", &["Côte d'Ivoire", "Cote d'Ivoire", "Ivory Coast"]),
    ("HRV", &["Croatia"]),
    ("CUB", &["Cuba"]),
    ("CYP", &["Cyprus"]),
    ("CZE", &["Czechia", "Czech Republic", "Czech Rep."]),
    ("DNK", &["Denmark"]),
    ("DJI", &["Djibouti"]),
    ("DMA", &["Dominica"]),
    ("DOM", &["Dominican Republic", "Dominican Rep."]),
    ("ECU", &["Ecuador"]),
    ("EGY", &["Egypt", "Egypt, Arab Rep."]),
    ("SLV", &["El Salvador"]),
    ("GNQ", &["Equatorial Guinea"]),
    ("ERI", &["Eritrea"]),
    ("EST", &["Estonia"]),
    ("SWZ", &["Eswatini", "Swaziland"]),
    ("ETH", &["Ethiopia"]),
    ("FJI", &["Fiji"]),
    ("FIN", &["Finland"]),
    ("FRA", &["France"]),
    ("GAB", &["Gabon"]),
    ("GMB", &["Gambia", "The Gambia", "Gambia, The"]),
    ("GEO", &["Georgia"]),
    ("DEU", &["Germany", "Deutschland"]),
    ("GHA", &["Ghana"]),
    ("GRC", &["Greece"]),
    ("GRD", &["Grenada"]),
    ("GTM", &["Guatemala"]),
    ("GIN", &["Guinea"]),
    ("GNB", &["Guinea-Bissau", "Guinea Bissau"]),
    ("GUY", &["Guyana"]),
    ("HTI", &["Haiti"]),
    ("HND", &["Honduras"]),
    ("HUN", &["Hungary"]),
    ("ISL", &["Iceland"]),
    ("IND", &["India"]),
    ("IDN", &["Indonesia"]),
    (
        "IRN",
        &[
            "Iran",
            "Iran, Islamic Rep.",
            "Islamic Republic of Iran",
            "Iran (Islamic Republic of)",
        ],
    ),
    ("IRQ", &["Iraq"]),
    ("IRL", &["Ireland", "Republic of Ireland", "Eire"]),
    ("ISR", &["Israel"]),
    ("ITA", &["Italy", "Italia"]),
    ("JAM", &["Jamaica"]),
    ("JPN", &["Japan"]),
    ("JOR", &["Jordan"]),
    ("KAZ", &["Kazakhstan"]),
    ("KEN", &["Kenya"]),
    ("KIR", &["Kiribati"]),
    (
        "PRK",
        &[
            "North Korea",
            "Korea, Dem. People's Rep.",
            "Democratic People's Republic of Korea",
            "DPRK",
            "Korea DPR",
        ],
    ),
    (
        "KOR",
        &[
            "South Korea",
            "Korea, Rep.",
            "Republic of Korea",
            "Korea",
            "Korea, Republic of",
        ],
    ),
    ("KOS", &["Kosovo", "XKX"]),
    ("KWT", &["Kuwait"]),
    ("KGZ", &["Kyrgyzstan", "Kyrgyz Republic"]),
    (
        "LAO",
        &["Laos", "Lao PDR", "Lao People's Democratic Republic"],
    ),
    ("LVA", &["Latvia"]),
    ("LBN", &["Lebanon"]),
    ("LSO", &["Lesotho"]),
    ("LBR", &["Liberia"]),
    ("LBY", &["Libya"]),
    ("LIE", &["Liechtenstein"]),
    ("LTU", &["Lithuania"]),
    ("LUX", &["Luxembourg"]),
    ("MDG", &["Madagascar"]),
    ("MWI", &["Malawi"]),
    ("MYS", &["Malaysia"]),
    ("MDV", &["Maldives"]),
    ("MLI", &["Mali"]),
    ("MLT", &["Malta"]),
    ("MHL", &["Marshall Islands"]),
    ("MRT", &["Mauritania"]),
    ("MUS", &["Mauritius"]),
    ("MEX", &["Mexico"]),
    (
        "FSM",
        &[
            "Micronesia",
            "Micronesia, Fed. Sts.",
            "Federated States of Micronesia",
        ],
    ),
    ("MDA", &["Moldova", "Republic of Moldova"]),
    ("MCO", &["Monaco"]),
    ("MNG", &["Mongolia"]),
    ("MNE", &["Montenegro"]),
    ("MAR", &["Morocco"]),
    ("MOZ", &["Mozambique"]),
    ("MMR", &["Myanmar", "Burma"]),
    ("NAM", &["Namibia"]),
    ("NRU", &["Nauru"]),
    ("NPL", &["Nepal"]),
    ("NLD", &["Netherlands", "The Netherlands", "Holland"]),
    ("NZL", &["New Zealand"]),
    ("NIC", &["Nicaragua"]),
    ("NER", &["Niger"]),
    ("NGA", &["Nigeria"]),
    (
        "MKD",
        &[
            "North Macedonia",
            "Macedonia",
            "Republic of North Macedonia",
        ],
    ),
    ("NOR", &["Norway"]),
    ("OMN", &["Oman"]),
    ("PAK", &["Pakistan"]),
    ("PLW", &["Palau"]),
    (
        "PSE",
        &[
            "Palestine",
            "State of Palestine",
            "West Bank and Gaza",
            "Palestinian Territories",
        ],
    ),
    ("PAN", &["Panama"]),
    ("PNG", &["Papua New Guinea"]),
    ("PRY", &["Paraguay"]),
    ("PER", &["Peru"]),
    ("PHL", &["Philippines"]),
    ("POL", &["Poland"]),
    ("PRT", &["Portugal"]),
    ("QAT", &["Qatar"]),
    ("ROU", &["Romania"]),
    ("RUS", &["Russia", "Russian Federation"]),
    ("RWA", &["Rwanda"]),
    ("KNA", &["Saint Kitts and Nevis", "St. Kitts and Nevis"]),
    ("LCA", &["Saint Lucia", "St. Lucia"]),
    (
        "VCT",
        &[
            "Saint Vincent and the Grenadines",
            "St. Vincent and the Grenadines",
        ],
    ),
    ("WSM", &["Samoa"]),
    ("SMR", &["San Marino"]),
    ("STP", &["Sao Tome and Principe", "São Tomé and Príncipe"]),
    ("SAU", &["Saudi Arabia"]),
    ("SEN", &["Senegal"]),
    ("SRB", &["Serbia"]),
    ("SYC", &["Seychelles"]),
    ("SLE", &["Sierra Leone"]),
    ("SGP", &["Singapore"]),
    ("SVK", &["Slovakia", "Slovak Republic"]),
    ("SVN", &["Slovenia"]),
    ("SLB", &["Solomon Islands"]),
    ("SOM", &["Somalia"]),
    ("SOL", &["Somaliland"]),
    ("ZAF", &["South Africa"]),
    ("SSD", &["South Sudan"]),
    ("ESP", &["Spain", "España"]),
    ("LKA", &["Sri Lanka"]),
    ("SDN", &["Sudan"]),
    ("SUR", &["Suriname"]),
    ("SWE", &["Sweden"]),
    ("CHE", &["Switzerland"]),
    ("SYR", &["Syria", "Syrian Arab Republic"]),
    ("TWN", &["Taiwan", "Taiwan, China", "Chinese Taipei"]),
    ("TJK", &["Tajikistan"]),
    ("TZA", &["Tanzania", "United Republic of Tanzania"]),
    ("THA", &["Thailand"]),
    ("TLS", &["Timor-Leste", "East Timor"]),
    ("TGO", &["Togo"]),
    ("TON", &["Tonga"]),
    ("TTO", &["Trinidad and Tobago", "Trinidad & Tobago"]),
    ("TUN", &["Tunisia"]),
    ("TUR", &["Turkey", "Türkiye", "Turkiye"]),
    ("TKM", &["Turkmenistan"]),
    ("TUV", &["Tuvalu"]),
    ("UGA", &["Uganda"]),
    ("UKR", &["Ukraine"]),
    ("ARE", &["United Arab Emirates", "UAE", "Emirates"]),
    (
        "GBR",
        &[
            "United Kingdom",
            "UK",
            "U.K.",
            "Great Britain",
            "Britain",
            "England",
            "United Kingdom of Great Britain and Northern Ireland",
        ],
    ),
    (
        "USA",
        &[
            "United States",
            "United States of America",
            "US",
            "U.S.",
            "U.S.A.",
            "America",
        ],
    ),
    ("URY", &["Uruguay"]),
    ("UZB", &["Uzbekistan"]),
    ("VUT", &["Vanuatu"]),
    ("VAT", &["Vatican", "Vatican City", "Holy See"]),
    (
        "VEN",
        &[
            "Venezuela",
            "Venezuela, RB",
            "Bolivarian Republic of Venezuela",
        ],
    ),
    ("VNM", &["Vietnam", "Viet Nam"]),
    ("YEM", &["Yemen", "Yemen, Rep."]),
    ("ZMB", &["Zambia"]),
    ("ZWE", &["Zimbabwe"]),
    // Territories that appear on the world map or in common datasets.
    ("ATA", &["Antarctica"]),
    (
        "ATF",
        &[
            "French Southern Territories",
            "French Southern and Antarctic Lands",
        ],
    ),
    ("CYN", &["Northern Cyprus", "N. Cyprus"]),
    ("ESH", &["Western Sahara", "W. Sahara"]),
    ("FLK", &["Falkland Islands", "Falkland Is.", "Malvinas"]),
    ("GRL", &["Greenland"]),
    ("NCL", &["New Caledonia"]),
    ("PRI", &["Puerto Rico"]),
    (
        "HKG",
        &["Hong Kong", "Hong Kong SAR, China", "Hong Kong SAR"],
    ),
    ("MAC", &["Macao", "Macau", "Macao SAR, China"]),
    ("GUM", &["Guam"]),
    ("BMU", &["Bermuda"]),
    ("CYM", &["Cayman Islands"]),
    ("ABW", &["Aruba"]),
    ("CUW", &["Curaçao", "Curacao"]),
    ("PYF", &["French Polynesia"]),
    ("GUF", &["French Guiana"]),
    ("GLP", &["Guadeloupe"]),
    ("MTQ", &["Martinique"]),
    ("REU", &["Réunion", "Reunion"]),
    ("FRO", &["Faroe Islands"]),
    ("GIB", &["Gibraltar"]),
    ("IMN", &["Isle of Man"]),
    ("VGB", &["British Virgin Islands"]),
    (
        "VIR",
        &[
            "U.S. Virgin Islands",
            "US Virgin Islands",
            "Virgin Islands (U.S.)",
        ],
    ),
];

/// Normalise a geo label: lowercase, accents folded, every non-alphanumeric run -> one space.
/// Mirrors [`normalize_sql`] so SQL-side and Rust-side matching agree.
pub fn normalize(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut space = false;
    for ch in value.chars().flat_map(char::to_lowercase) {
        let c = fold_accent(ch);
        if c.is_ascii_alphanumeric() {
            if space && !out.is_empty() {
                out.push(' ');
            }
            space = false;
            out.push(c);
        } else {
            space = true;
        }
    }
    out
}

fn fold_accent(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => 'a',
        'ç' | 'č' | 'ć' => 'c',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ě' => 'e',
        'ì' | 'í' | 'î' | 'ï' | 'ī' => 'i',
        'ñ' | 'ń' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' => 'o',
        'ù' | 'ú' | 'û' | 'ü' | 'ū' => 'u',
        'ý' | 'ÿ' => 'y',
        'š' | 'ś' | 'ş' => 's',
        'ž' | 'ź' | 'ż' => 'z',
        'ř' => 'r',
        'ğ' => 'g',
        'ł' => 'l',
        other => other,
    }
}

/// DuckDB expression with the same normalisation as [`normalize`] applied to `expr`.
pub fn normalize_sql(expr: &str) -> String {
    format!(
        "trim(regexp_replace(strip_accents(lower(CAST({expr} AS VARCHAR))), '[^a-z0-9]+', ' ', 'g'))"
    )
}

/// Normalised key -> ISO3 lookup (built once).
pub fn lookup() -> &'static BTreeMap<String, &'static str> {
    static MAP: OnceLock<BTreeMap<String, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut m = BTreeMap::new();
        // Codes first so a code never gets shadowed by another country's alias.
        for (iso, _) in COUNTRIES {
            m.insert(normalize(iso), *iso);
        }
        for (iso, names) in COUNTRIES {
            for n in *names {
                m.entry(normalize(n)).or_insert(*iso);
            }
        }
        m
    })
}

/// Resolve an ISO3 code or English country name/alias to its ISO3 code.
pub fn country_iso3(value: &str) -> Option<&'static str> {
    let key = normalize(value);
    if key.is_empty() {
        return None;
    }
    lookup().get(&key).copied()
}

/// `SELECT`-able `VALUES` relation `(k, iso)` of every normalised key, for SQL-side mapping.
pub fn values_sql() -> &'static str {
    static SQL: OnceLock<String> = OnceLock::new();
    SQL.get_or_init(|| {
        let rows: Vec<String> = lookup()
            .iter()
            .map(|(k, iso)| format!("('{}','{iso}')", k.replace('\'', "''")))
            .collect();
        format!("(VALUES {}) AS __kalq_geo_keys(k, iso)", rows.join(","))
    })
}

/// Choropleth disclosure: distinct non-empty geo values in `data` that match no country.
/// `None` for other marks or when the geo column is absent.
pub fn unmatched_geo(spec: &crate::spec::ChartSpec, data: &crate::spec::DataTable) -> Option<u64> {
    if spec.mark != crate::spec::Mark::Choropleth {
        return None;
    }
    let geo = spec.encodings.geo.as_ref()?;
    let i = data.col_index_ignore_case(&geo.field)?;
    let mut missing = std::collections::BTreeSet::new();
    for row in &data.rows {
        let label = match row.get(i) {
            Some(serde_json::Value::String(s)) => s.trim().to_string(),
            Some(serde_json::Value::Null) | None => continue,
            Some(v) => v.to_string(),
        };
        if !label.is_empty() && country_iso3(&label).is_none() {
            missing.insert(label);
        }
    }
    Some(missing.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_resolve() {
        assert_eq!(country_iso3(" united   STATES "), Some("USA"));
        assert_eq!(country_iso3("Côte d’Ivoire"), Some("CIV"));
        assert_eq!(country_iso3("ivory coast"), Some("CIV"));
        assert_eq!(country_iso3("deu"), Some("DEU"));
        assert_eq!(country_iso3("Atlantis"), None);
    }
}
