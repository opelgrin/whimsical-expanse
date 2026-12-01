//! Simulation and calendar time.
//!
//! The simulation counts time in [`Tick`]s: whole steps of action time.
//! [`Calendar`] derives calendar time ([`Date`] and [`Season`]) from the tick
//! count without storing any mutable clock state.

use std::error::Error;
use std::fmt;
use std::str::FromStr;

/// A point in simulation time: the number of ticks since the world began.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Tick(u64);

impl Tick {
    /// The moment the world begins.
    pub const ZERO: Self = Self(0);

    /// Creates the tick with the given count.
    #[must_use]
    pub const fn new(count: u64) -> Self {
        Self(count)
    }

    /// The number of ticks since the world began.
    #[must_use]
    pub const fn count(self) -> u64 {
        self.0
    }

    /// The tick `ticks` later.
    ///
    /// # Panics
    ///
    /// Panics if the count overflows. At 60 ticks per second, that takes
    /// billions of years.
    #[must_use]
    pub const fn after(self, ticks: u64) -> Self {
        match self.0.checked_add(ticks) {
            Some(count) => Self(count),
            None => panic!("tick count overflow"),
        }
    }
}

/// One of the four seasons of a calendar year, starting with spring.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Season {
    Spring,
    Summer,
    Autumn,
    Winter,
}

impl Season {
    /// The number of seasons in a year.
    pub const COUNT: usize = 4;

    /// All seasons in calendar order, starting with spring.
    pub const ALL: [Self; Self::COUNT] = [Self::Spring, Self::Summer, Self::Autumn, Self::Winter];

    /// Zero-based index in calendar order (`0..4`).
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Spring => 0,
            Self::Summer => 1,
            Self::Autumn => 2,
            Self::Winter => 3,
        }
    }

    /// The season at calendar index `index`, or `None` if `index >= 4`.
    #[must_use]
    pub const fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::Spring),
            1 => Some(Self::Summer),
            2 => Some(Self::Autumn),
            3 => Some(Self::Winter),
            _ => None,
        }
    }

    /// The season half a year apart (opposite hemisphere).
    #[must_use]
    pub const fn opposite(self) -> Self {
        match self {
            Self::Spring => Self::Autumn,
            Self::Summer => Self::Winter,
            Self::Autumn => Self::Spring,
            Self::Winter => Self::Summer,
        }
    }

    /// Display name of the season.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Spring => "Spring",
            Self::Summer => "Summer",
            Self::Autumn => "Autumn",
            Self::Winter => "Winter",
        }
    }
}

impl fmt::Display for Season {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Returned when a string does not name a [`Season`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseSeasonError {
    input: String,
}

impl fmt::Display for ParseSeasonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "unknown season `{}` (expected spring, summer, autumn, or winter)",
            self.input
        )
    }
}

impl Error for ParseSeasonError {}

impl FromStr for Season {
    type Err = ParseSeasonError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "spring" => Ok(Self::Spring),
            "summer" => Ok(Self::Summer),
            "autumn" => Ok(Self::Autumn),
            "winter" => Ok(Self::Winter),
            _ => Err(ParseSeasonError {
                input: s.to_owned(),
            }),
        }
    }
}

/// Why a [`Calendar`] configuration is invalid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvalidCalendar {
    /// A day must last at least one tick.
    ZeroTicksPerDay,
    /// A season must last at least one day.
    ZeroDaysPerSeason,
    /// The total number of ticks in a year overflows `u64`.
    YearOverflow,
}

impl fmt::Display for InvalidCalendar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroTicksPerDay => write!(f, "a day must last at least one tick"),
            Self::ZeroDaysPerSeason => write!(f, "a season must last at least one day"),
            Self::YearOverflow => write!(f, "ticks per year overflows 64 bits"),
        }
    }
}

impl Error for InvalidCalendar {}

/// How simulation ticks map onto days, seasons, and years.
///
/// The calendar knows nothing of latitude: south of the equator, local seasons
/// shift by half a year elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Calendar {
    ticks_per_day: u64,
    days_per_season: u64,
    start_season: Season,
}

impl Calendar {
    /// Creates a calendar where each day lasts `ticks_per_day` ticks, each
    /// season lasts `days_per_season` days, and tick 0 begins on day 1 of
    /// `start_season`.
    ///
    /// # Errors
    ///
    /// Returns [`InvalidCalendar`] if either length is zero or if the ticks in
    /// a full four-season year overflow `u64`.
    ///
    /// # Panics
    ///
    /// Never: four seasons fit in `u64`.
    pub fn new(
        ticks_per_day: u64,
        days_per_season: u64,
        start_season: Season,
    ) -> Result<Self, InvalidCalendar> {
        if ticks_per_day == 0 {
            return Err(InvalidCalendar::ZeroTicksPerDay);
        }
        if days_per_season == 0 {
            return Err(InvalidCalendar::ZeroDaysPerSeason);
        }
        let seasons = u64::try_from(Season::COUNT).expect("4 fits in u64");
        days_per_season
            .checked_mul(seasons)
            .and_then(|days| days.checked_mul(ticks_per_day))
            .ok_or(InvalidCalendar::YearOverflow)?;
        Ok(Self {
            ticks_per_day,
            days_per_season,
            start_season,
        })
    }

    /// Ticks in one day.
    #[must_use]
    pub const fn ticks_per_day(self) -> u64 {
        self.ticks_per_day
    }

    /// Days in one season.
    #[must_use]
    pub const fn days_per_season(self) -> u64 {
        self.days_per_season
    }

    /// The season at tick 0.
    #[must_use]
    pub const fn start_season(self) -> Season {
        self.start_season
    }

    /// Days in a full four-season year.
    #[must_use]
    pub const fn days_per_year(self) -> u64 {
        self.days_per_season * 4
    }

    /// Ticks in one season.
    #[must_use]
    pub const fn ticks_per_season(self) -> u64 {
        self.ticks_per_day * self.days_per_season
    }

    /// Ticks in a full four-season year.
    #[must_use]
    pub const fn ticks_per_year(self) -> u64 {
        self.ticks_per_day * self.days_per_year()
    }

    /// The calendar date at `tick`.
    ///
    /// # Panics
    ///
    /// Never: year, day of year, and season index are bounded by `u64` and `0..4`.
    #[must_use]
    pub fn date(self, tick: Tick) -> Date {
        let elapsed_days = tick.count() / self.ticks_per_day;
        let tick_of_day = tick.count() % self.ticks_per_day;
        let start_day_offset = u64::try_from(self.start_season.index()).expect("0..4 fits in u64")
            * self.days_per_season;
        let calendar_day = u128::from(elapsed_days) + u128::from(start_day_offset);
        let days_per_year = u128::from(self.days_per_year());
        let year = u64::try_from(calendar_day / days_per_year).expect("year fits in u64");
        let day_of_year =
            u64::try_from(calendar_day % days_per_year).expect("day_of_year fits in u64");
        let season_index =
            usize::try_from(day_of_year / self.days_per_season).expect("season index is 0..4");
        let season = Season::ALL[season_index];
        let day_of_season = day_of_year % self.days_per_season;
        Date {
            day: elapsed_days,
            year,
            season,
            day_of_season,
            day_of_year,
            tick_of_day,
            ticks_per_day: self.ticks_per_day,
            days_per_season: self.days_per_season,
        }
    }
}

/// A calendar date derived from a [`Tick`] and a [`Calendar`].
///
/// Day, year, day-of-season, and day-of-year are all zero-based; UI formatting
/// adds 1 when displaying human-readable dates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Date {
    day: u64,
    year: u64,
    season: Season,
    day_of_season: u64,
    day_of_year: u64,
    tick_of_day: u64,
    ticks_per_day: u64,
    days_per_season: u64,
}

impl Date {
    /// Whole days elapsed since tick 0.
    #[must_use]
    pub const fn day(self) -> u64 {
        self.day
    }

    /// Zero-based calendar year (every year begins with spring).
    #[must_use]
    pub const fn year(self) -> u64 {
        self.year
    }

    /// Calendar season (northern hemisphere).
    #[must_use]
    pub const fn season(self) -> Season {
        self.season
    }

    /// Zero-based day within the current season (`0..days_per_season`).
    #[must_use]
    pub const fn day_of_season(self) -> u64 {
        self.day_of_season
    }

    /// Zero-based day within the current year (`0..days_per_year`).
    #[must_use]
    pub const fn day_of_year(self) -> u64 {
        self.day_of_year
    }

    /// Tick within the current day (`0..ticks_per_day`).
    #[must_use]
    pub const fn tick_of_day(self) -> u64 {
        self.tick_of_day
    }

    /// Days in one season of the calendar that produced this date.
    #[must_use]
    pub const fn days_per_season(self) -> u64 {
        self.days_per_season
    }

    /// Days in one year of the calendar that produced this date.
    #[must_use]
    pub const fn days_per_year(self) -> u64 {
        self.days_per_season * 4
    }

    /// Fraction of the current day elapsed, in `[0, 1)`.
    #[must_use]
    pub fn time_of_day(self) -> f64 {
        #[expect(
            clippy::cast_precision_loss,
            reason = "time of day is a ratio for presentation and climate"
        )]
        {
            self.tick_of_day as f64 / self.ticks_per_day as f64
        }
    }

    /// Whole `(hour, minute)` on a 24-hour clock for the current tick of the day.
    ///
    /// # Panics
    ///
    /// Never: `tick_of_day < ticks_per_day`, so hours are in `0..24` and
    /// minutes in `0..60`.
    #[must_use]
    pub fn hour_and_minute(self) -> (u8, u8) {
        let total_minutes = u128::from(self.tick_of_day) * 1440 / u128::from(self.ticks_per_day);
        let hour = u8::try_from(total_minutes / 60).expect("hour is in 0..24");
        let minute = u8::try_from(total_minutes % 60).expect("minute is in 0..60");
        (hour, minute)
    }

    /// Fraction of the calendar year elapsed since spring day 0, in `[0, 1)`.
    #[must_use]
    pub fn year_progress(self) -> f64 {
        let ticks_in_year = u128::from(self.days_per_year()) * u128::from(self.ticks_per_day);
        let elapsed_in_year = u128::from(self.day_of_year) * u128::from(self.ticks_per_day)
            + u128::from(self.tick_of_day);
        #[expect(
            clippy::cast_precision_loss,
            reason = "year progress is a ratio in [0, 1) for climate curves"
        )]
        {
            elapsed_in_year as f64 / ticks_in_year as f64
        }
    }
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// Catches off-by-one errors at day, season, and year rollovers, or wrong
    /// clock / year-progress ratios. Expected values worked out by hand for a
    /// 10-tick day and 3-day season (30 ticks/season, 120 ticks/year).
    #[test]
    fn date_boundaries_at_day_season_and_year_transitions() {
        let calendar = Calendar::new(10, 3, Season::Spring).expect("valid calendar");
        assert_eq!(calendar.days_per_year(), 12);
        assert_eq!(calendar.ticks_per_season(), 30);
        assert_eq!(calendar.ticks_per_year(), 120);

        // Tick 0: very start of Year 0, Spring day 0, 00:00.
        let start = calendar.date(Tick::ZERO);
        assert_eq!(start.day(), 0);
        assert_eq!(start.year(), 0);
        assert_eq!(start.season(), Season::Spring);
        assert_eq!(start.day_of_season(), 0);
        assert_eq!(start.day_of_year(), 0);
        assert_eq!(start.tick_of_day(), 0);
        assert_eq!(start.hour_and_minute(), (0, 0));
        assert!((start.time_of_day() - 0.0).abs() < 1e-12);
        assert!((start.year_progress() - 0.0).abs() < 1e-12);

        // Tick 9: last tick of day 0 (9/10 of the day = 21:36).
        let end_day_0 = calendar.date(Tick::new(9));
        assert_eq!(end_day_0.day(), 0);
        assert_eq!(end_day_0.tick_of_day(), 9);
        assert_eq!(end_day_0.hour_and_minute(), (21, 36));
        assert!((end_day_0.time_of_day() - 0.9).abs() < 1e-12);

        // Tick 10: first tick of day 1.
        let start_day_1 = calendar.date(Tick::new(10));
        assert_eq!(start_day_1.day(), 1);
        assert_eq!(start_day_1.day_of_season(), 1);
        assert_eq!(start_day_1.day_of_year(), 1);
        assert_eq!(start_day_1.tick_of_day(), 0);

        // Tick 29: last tick of Spring (day 2, tick 9).
        let end_spring = calendar.date(Tick::new(29));
        assert_eq!(end_spring.season(), Season::Spring);
        assert_eq!(end_spring.day_of_season(), 2);
        assert_eq!(end_spring.tick_of_day(), 9);

        // Tick 30: first tick of Summer (day 3 of year, day 0 of Summer).
        let start_summer = calendar.date(Tick::new(30));
        assert_eq!(start_summer.year(), 0);
        assert_eq!(start_summer.season(), Season::Summer);
        assert_eq!(start_summer.day_of_season(), 0);
        assert_eq!(start_summer.day_of_year(), 3);
        assert_eq!(start_summer.tick_of_day(), 0);
        assert!((start_summer.year_progress() - 0.25).abs() < 1e-12);

        // Tick 45: exact middle of Summer (45 / 120 = 0.375).
        let midsummer = calendar.date(Tick::new(45));
        assert_eq!(midsummer.season(), Season::Summer);
        assert!((midsummer.year_progress() - 0.375).abs() < 1e-12);

        // Tick 119: last tick of Year 0 (Winter day 2, tick 9).
        let end_year_0 = calendar.date(Tick::new(119));
        assert_eq!(end_year_0.year(), 0);
        assert_eq!(end_year_0.season(), Season::Winter);
        assert_eq!(end_year_0.day_of_season(), 2);
        assert_eq!(end_year_0.day_of_year(), 11);
        assert_eq!(end_year_0.tick_of_day(), 9);

        // Tick 120: first tick of Year 1 (Spring day 0, tick 0).
        let start_year_1 = calendar.date(Tick::new(120));
        assert_eq!(start_year_1.day(), 12);
        assert_eq!(start_year_1.year(), 1);
        assert_eq!(start_year_1.season(), Season::Spring);
        assert_eq!(start_year_1.day_of_season(), 0);
        assert_eq!(start_year_1.day_of_year(), 0);
        assert_eq!(start_year_1.tick_of_day(), 0);
        assert!((start_year_1.year_progress() - 0.0).abs() < 1e-12);
    }

    /// Catches a start-season offset that fails to shift `day_of_year`,
    /// `year_progress`, or the rollover into Year 1.
    #[test]
    fn start_season_shifts_tick_zero_and_wraps_into_next_year() {
        let calendar = Calendar::new(10, 3, Season::Winter).expect("valid calendar");

        let tick_zero = calendar.date(Tick::ZERO);
        assert_eq!(tick_zero.day(), 0);
        assert_eq!(tick_zero.year(), 0);
        assert_eq!(tick_zero.season(), Season::Winter);
        assert_eq!(tick_zero.day_of_season(), 0);
        assert_eq!(tick_zero.day_of_year(), 9);
        assert!((tick_zero.year_progress() - 0.75).abs() < 1e-12);

        // One season (30 ticks) later is Year 1, Spring day 0.
        let after_winter = calendar.date(Tick::new(30));
        assert_eq!(after_winter.day(), 3);
        assert_eq!(after_winter.year(), 1);
        assert_eq!(after_winter.season(), Season::Spring);
        assert_eq!(after_winter.day_of_season(), 0);
        assert_eq!(after_winter.day_of_year(), 0);
        assert!((after_winter.year_progress() - 0.0).abs() < 1e-12);
    }

    /// Catches zero-length days/seasons (division by zero) or overflowing year
    /// tick counts.
    #[test]
    fn rejects_invalid_calendar_parameters() {
        assert_eq!(
            Calendar::new(0, 10, Season::Spring),
            Err(InvalidCalendar::ZeroTicksPerDay)
        );
        assert_eq!(
            Calendar::new(10, 0, Season::Spring),
            Err(InvalidCalendar::ZeroDaysPerSeason)
        );
        assert_eq!(
            Calendar::new(u64::MAX / 2, 1, Season::Spring),
            Err(InvalidCalendar::YearOverflow)
        );
    }

    /// Catches mismatched opposite seasons or season parsing accepting wrong
    /// names (such as `fall`).
    #[test]
    fn season_opposite_and_parsing_match_calendar_rules() {
        assert_eq!(Season::Spring.opposite(), Season::Autumn);
        assert_eq!(Season::Summer.opposite(), Season::Winter);
        assert_eq!(Season::Autumn.opposite(), Season::Spring);
        assert_eq!(Season::Winter.opposite(), Season::Summer);

        assert_eq!("spring".parse::<Season>(), Ok(Season::Spring));
        assert_eq!("SUMMER".parse::<Season>(), Ok(Season::Summer));
        assert_eq!("Autumn".parse::<Season>(), Ok(Season::Autumn));
        assert_eq!("winter".parse::<Season>(), Ok(Season::Winter));
        assert!("fall".parse::<Season>().is_err());
        assert!("".parse::<Season>().is_err());
    }
}
