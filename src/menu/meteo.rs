//! La météo, donnée par Open-Meteo : gratuit, sans compte. Seule la place de la ville choisie lui est envoyée.
use serde::{Deserialize, Serialize};

/// Une ville, telle qu'on la choisit dans les réglages.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct City {
    pub name: String,
    pub latitude: f32,
    pub longitude: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sky {
    Clear,
    Few,
    Cloud,
    Fog,
    Rain,
    Snow,
    Storm,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weather {
    pub degrees: i32,
    pub low: i32,
    pub high: i32,
    pub sky: Sky,
    pub day: bool,
    pub words: &'static str,
}

/// Le temps qu'il fait, d'après le numéro de l'Organisation météorologique mondiale.
fn sky(code: u32) -> (Sky, &'static str) {
    match code {
        0 => (Sky::Clear, "ciel dégagé"),
        1 => (Sky::Few, "peu de nuages"),
        2 => (Sky::Few, "éclaircies"),
        3 => (Sky::Cloud, "couvert"),
        45 | 48 => (Sky::Fog, "brouillard"),
        51..=57 => (Sky::Rain, "bruine"),
        61 | 80 => (Sky::Rain, "pluie faible"),
        63 | 81 => (Sky::Rain, "pluie"),
        65 | 82 => (Sky::Rain, "forte pluie"),
        66 | 67 => (Sky::Rain, "pluie verglaçante"),
        71 | 85 => (Sky::Snow, "neige faible"),
        73 | 77 => (Sky::Snow, "neige"),
        75 | 86 => (Sky::Snow, "forte neige"),
        95 => (Sky::Storm, "orage"),
        96 | 99 => (Sky::Storm, "orage et grêle"),
        _ => (Sky::Cloud, "nuageux"),
    }
}

pub fn address(c: &City) -> String {
    // Deux chiffres suffisent, à un kilomètre près.
    format!("https://api.open-meteo.com/v1/forecast?latitude={:.2}&longitude={:.2}&current=temperature_2m,weather_code,is_day&daily=temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=1", c.latitude, c.longitude)
}
pub fn read(answer: &[u8]) -> Option<Weather> {
    let v: serde_json::Value = serde_json::from_slice(answer).ok()?;
    let now = &v["current"];
    let (sky, words) = sky(now["weather_code"].as_u64()? as u32);
    let day = |k: &str| v["daily"][k][0].as_f64().map(|t| t.round() as i32);
    let degrees = now["temperature_2m"].as_f64()?.round() as i32;
    Some(Weather { degrees, low: day("temperature_2m_min").unwrap_or(degrees), high: day("temperature_2m_max").unwrap_or(degrees), sky, day: now["is_day"].as_u64() != Some(0), words })
}

/// Chercher une ville par son nom.
pub fn search(name: &str) -> String {
    let n: String = name.trim().bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    format!("https://geocoding-api.open-meteo.com/v1/search?name={n}&count=5&language=fr")
}
/// Les villes trouvées, avec de quoi distinguer celles qui portent le même nom.
pub fn cities(answer: &[u8]) -> Vec<(City, String)> {
    let v: serde_json::Value = serde_json::from_slice(answer).unwrap_or_default();
    let one = |c: &serde_json::Value| {
        let name = c["name"].as_str()?.to_string();
        let place = [c["admin1"].as_str(), c["country"].as_str()].into_iter().flatten().collect::<Vec<_>>().join(", ");
        Some((City { name, latitude: c["latitude"].as_f64()? as f32, longitude: c["longitude"].as_f64()? as f32 }, place))
    };
    v["results"].as_array().map(|a| a.iter().filter_map(one).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Une vraie réponse, relevée sur une machine d'essai.
    #[test]
    fn reads_the_weather() {
        let w = read(br#"{"current":{"time":"2026-12-25T20:45","interval":900,"temperature_2m":7.7,"weather_code":2,"is_day":0},"daily":{"time":["2026-12-25"],"temperature_2m_max":[10.7],"temperature_2m_min":[0.4]}}"#).unwrap();
        assert_eq!(w, Weather { degrees: 8, low: 0, high: 11, sky: Sky::Few, day: false, words: "\u{e9}claircies" });
        assert!(read(b"{}").is_none() && read(b"").is_none());
    }

    #[test]
    fn finds_a_city() {
        let a = r#"{"results":[{"name":"Lyon","latitude":45.74846,"longitude":4.84671,"country":"France","admin1":"Auvergne-Rh\u00f4ne-Alpes"},{"name":"Lyon","latitude":34.21,"longitude":-90.54,"country":"\u00c9tats-Unis","admin1":"Mississippi"},{"nom":"abîmé"}]}"#;
        let c = cities(a.as_bytes());
        assert_eq!(c.iter().map(|c| (c.0.name.as_str(), c.1.as_str())).collect::<Vec<_>>(), [("Lyon", "Auvergne-Rhône-Alpes, France"), ("Lyon", "Mississippi, États-Unis")]);
        assert!(address(&c[0].0).contains("latitude=45.75&longitude=4.85"));
        assert!(cities(b"{}").is_empty());
        assert_eq!(search(" Saint-Étienne "), "https://geocoding-api.open-meteo.com/v1/search?name=Saint%2D%C3%89tienne&count=5&language=fr");
    }
}
