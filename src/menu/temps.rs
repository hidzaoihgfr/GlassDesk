//! L'heure et les dates, comme on les dit.

/// Un moment, dans le fuseau de la personne.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Now {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    /// 0 : dimanche.
    pub weekday: u32,
    pub hour: u32,
    pub minute: u32,
    /// Secondes depuis 1970, pour les écarts.
    pub unix: u64,
}
const DAYS: [&str; 7] = ["dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi"];
const MONTHS: [&str; 12] = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];

impl Now {
    pub fn clock(&self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }
    /// « vendredi 25 décembre », et « 1er » pour le premier du mois.
    pub fn date(&self) -> String {
        let day = if self.day == 1 { "1er".to_string() } else { self.day.to_string() };
        format!("{} {day} {}", DAYS[self.weekday as usize % 7], MONTHS[(self.month as usize).clamp(1, 12) - 1])
    }
    /// Depuis combien de temps, en quelques mots.
    pub fn since(&self, then: u64) -> String {
        let s = self.unix.saturating_sub(then);
        // Ce qui s'est passé avant minuit compte pour la veille, même il y a une heure.
        let today = (self.hour * 3600 + self.minute * 60) as u64;
        match s {
            0..=89 => "à l'instant".into(),
            90..=3599 => format!("il y a {} min", (s + 30) / 60),
            _ if s <= today => format!("il y a {} h", (s / 3600).max(1)),
            _ => match (s - today).div_ceil(86400) {
                1 => "hier".into(),
                n @ 2..=6 => DAYS[(self.weekday as usize + 7 - n as usize) % 7].into(),
                n @ 7..=30 => format!("il y a {n} jours"),
                _ => "il y a longtemps".into(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_the_date_and_how_long_ago() {
        let n = Now { year: 2026, month: 12, day: 25, weekday: 5, hour: 16, minute: 1, unix: 1_798_214_460 };
        assert_eq!((n.clock().as_str(), n.date().as_str()), ("16:01", "vendredi 25 décembre"));
        assert_eq!(Now { day: 1, month: 8, weekday: 6, ..n }.date(), "samedi 1er août");
        let ago = |s: u64| n.since(n.unix - s);
        assert_eq!([ago(5), ago(120), ago(3000), ago(3700), ago(8 * 3600)], ["à l'instant", "il y a 2 min", "il y a 50 min", "il y a 1 h", "il y a 8 h"]);
        assert_eq!([ago(17 * 3600), ago(40 * 3600), ago(41 * 3600), ago(10 * 86400), ago(90 * 86400)], ["hier", "hier", "mercredi", "il y a 10 jours", "il y a longtemps"]);
        // Un moment à venir, quand l'heure du PC a été changée.
        assert_eq!(n.since(n.unix + 500), "à l'instant");
    }
}
