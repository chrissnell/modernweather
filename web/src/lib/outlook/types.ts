// The outlook's inputs, its structured output, and its thresholds. All values
// are in canonical US units: °F, mph, inches. The renderer converts.

import type { CodedWeather, Precipitation } from './codedWeather';

/** One forecast period, hourly or daily. */
export interface OutlookPeriod {
  time: Date;
  /** The hourly temperature. Daily periods use `highF`/`lowF`. */
  temperatureF?: number;
  highF?: number;
  lowF?: number;
  /** Chance of precipitation, 0–100. */
  pop: number;
  /** Liquid precipitation, which includes the water in any snow. */
  precipitationIn: number;
  snowIn: number;
  iceIn: number;
  windGustMph?: number;
  weather: CodedWeather;
  /** The hourly feels-like (wind chill or heat index); daily, the feels-like low. */
  feelsLikeF?: number;
  windSpeedMph?: number;
}

/**
 * What the station measures now. The snowfall rate is left out: it is derived
 * from snow-depth changes and is often wrong, so the forecast decides whether it is snowing.
 */
export interface OutlookConditions {
  temperatureF: number;
  windGustMph: number;
  rainRateInPerHour?: number;
}

export type PressureKind = 'fallingQuickly' | 'falling' | 'steady' | 'rising' | 'risingQuickly';

/** The 3-hour barometric pressure change. */
export interface PressureTendency {
  changeHPa: number;
}

export function pressureKind({ changeHPa }: PressureTendency): PressureKind {
  const magnitude = Math.abs(changeHPa);
  if (magnitude < 1) return 'steady';
  if (magnitude > 3.5) return changeHPa > 0 ? 'risingQuickly' : 'fallingQuickly';
  return changeHPa > 0 ? 'rising' : 'falling';
}

/**
 * When something happens, relative to now in the station's time zone. Further
 * out: a weekday (1 = Sunday), or that day's night.
 */
export type TimeWord =
  | 'thisMorning'
  | 'thisAfternoon'
  | 'thisEvening'
  | 'tonight'
  | 'overnight'
  | 'tomorrow'
  | 'tomorrowNight'
  | { weekday: number; night: boolean };

/** A day relative to today. `nextWeek` when 7 or more days ahead, to tell two Saturdays apart. */
export type DayWord = 'today' | 'tomorrow' | { weekday: number; nextWeek: boolean };

/** A local clock hour, 0–23. */
export type ClockHour = number;

export type TemperatureTrend = 'warmer' | 'colder';
export type TemperatureCharacter = 'veryCold' | 'cold' | 'mild' | 'warm' | 'hot';

/** A change in the highs of at least `RULES.temperatureChangeF`. */
export interface TemperatureChange {
  trend: TemperatureTrend;
  /** At least `RULES.largeTemperatureChangeF`: "much colder". */
  isLarge: boolean;
  /** The high it changes to; it picks "milder" or "warmer" wording. */
  highF: number;
}

export type SwingFeel = 'coldSnap' | 'heatBuilding' | 'reliefFromCold' | 'reliefFromHeat';

/** A large swing in the highs or the lows over the next few days (ten days only). */
export interface TemperatureSwing {
  measure: 'highs' | 'lows';
  trend: TemperatureTrend;
  feel?: SwingFeel;
  fromF: number;
  fromDay: DayWord;
  toF: number;
  toDay: DayWord;
  /** Colder swings in the highs: the coldest low through the day after the coldest high. */
  lowF?: number;
  lowDay?: DayWord;
}

/** The days the ten-day forecast starts with, until the first change. */
export interface DaySpell {
  /** Dry days (no character when no high is known), or wet days. */
  kind: { dry: true; character?: TemperatureCharacter } | { dry: false; precipitation: Precipitation };
  through: DayWord;
  dayCount: number;
  /** The spell runs to the end of the forecast: "for the next 10 days". */
  coversForecast: boolean;
  /** Wet spells: a large swing during the spell. "Snow and much colder through Tuesday". */
  temperature?: TemperatureChange;
}

export type ConditionsFeel = 'aboveFreezing' | 'belowFreezing' | 'nearFreezing' | { character: TemperatureCharacter };

export type WindWord = 'calm' | 'light' | 'breezy' | 'windy';

/** A headline phrase, in priority order for the Live card. */
export type OutlookPhrase =
  | { kind: 'precipitationMovingIn'; precipitation: Precipitation; time: TimeWord }
  | { kind: 'precipitationTaperingOff'; precipitation: Precipitation; time: TimeWord }
  | { kind: 'clearing'; time: TimeWord }
  | { kind: 'turningColder' }
  | { kind: 'warmingUp' }
  | { kind: 'warmerTomorrow' }
  | { kind: 'gettingWindy'; time: TimeWord; gustMph: number }
  | { kind: 'littleChange' }
  | { kind: 'pressure'; tendency: PressureKind }
  | { kind: 'spell'; spell: DaySpell }
  | { kind: 'change'; precipitation: Precipitation; drying: boolean; temperature?: TemperatureChange }
  | { kind: 'conditions'; weather: CodedWeather; night: boolean; feel?: ConditionsFeel; time: TimeWord };

export type AmountKind = 'snow' | 'rain' | 'ice' | 'liquid';

/** `liquid` is a period's liquid total, which includes the water in its snow. */
export interface Amount {
  kind: AmountKind;
  inches: number;
}

/** A concrete fact for the detail line. */
export type OutlookFact =
  | { kind: 'precipitationStarts'; precipitation: Precipitation; time: TimeWord; chance: number; amountIn?: number }
  | { kind: 'precipitationEnds'; precipitation: Precipitation; time: TimeWord }
  | { kind: 'gusts'; mph: number; time: TimeWord }
  | { kind: 'low'; f: number; time: TimeWord }
  | { kind: 'high'; f: number; time: TimeWord }
  | { kind: 'tomorrow'; weather: CodedWeather; trend?: TemperatureTrend; highF: number }
  | { kind: 'pressureOutlook'; tendency: PressureKind }
  | { kind: 'highs'; lowestF: number; highestF: number; through: DayWord }
  | { kind: 'precipitationTotal'; precipitation: Precipitation; amounts: Amount[]; from: DayWord; to: DayWord }
  | { kind: 'lowsNear'; f: number; day: DayWord }
  | { kind: 'highsNear'; f: number; day: DayWord }
  | { kind: 'temperatureSwing'; swing: TemperatureSwing }
  | { kind: 'upTo'; f: number; hour: ClockHour }
  | { kind: 'downTo'; f: number; hour: ClockHour }
  | { kind: 'feelsLike'; f: number; hour: ClockHour }
  | { kind: 'wind'; word: WindWord; gustMph?: number }
  | { kind: 'noPrecipitation' };

export interface Outlook {
  /** One or two phrases. */
  headline: OutlookPhrase[];
  detail: OutlookFact[];
}

/** The day detail sheet's note facts. */
export type DayNoteFact =
  /** Amounts at least `RULES.minimumAmountIn`; empty when likely but too small to give. */
  | { kind: 'precipitation'; precipitation: Precipitation; amounts: Amount[] }
  /** A possible but not likely chance: "40% chance of snow". */
  | { kind: 'chance'; precipitation: Precipitation; chance: number }
  | { kind: 'ice'; inches: number }
  /** Compared with the next day: "Turning much colder at night". */
  | { kind: 'turning'; change: TemperatureChange }
  | { kind: 'gusts'; mph: number }
  /** Nothing else to say and a low chance. */
  | { kind: 'dry' };

export interface DayNote {
  facts: DayNoteFact[];
}

/** What the outlook covers: the Live card through tomorrow, or the Forecast tab's ten days or 24 hours. */
export type Horizon = 'live' | 'tenDay' | 'next24Hours';

export const RULES = {
  likelyPop: 50,
  dryPop: 30,
  movingInWindowMs: 6 * 3600_000,
  clearingWindowMs: 12 * 3600_000,
  temperatureWindowMs: 12 * 3600_000,
  temperatureChangeF: 8,
  /** A change at least this large is "much" colder or warmer. */
  largeTemperatureChangeF: 16,
  windyGustMph: 30,
  windyGustRiseMph: 15,
  /** Tomorrow's high must differ from today's by this much to be called warmer or colder. */
  tomorrowTrendF: 3,
  maxHeadlinePhrases: 2,
  maxDetailFacts: 3,
  hourlyPeriodMs: 3600_000,
  minimumAmountIn: 0.1,
  /** Where each temperature character starts: below `coldFromF` is very cold. */
  coldFromF: 15,
  mildFromF: 33,
  warmFromF: 60,
  hotFromF: 80,
  freezingF: 32,
  /** The 24-hour headline says "above/below freezing" within this many degrees of 32 °F. */
  freezingNearbyF: 10,
  /** Below this wind speed the next 24 hours are calm; below `lightWindMph`, light. */
  calmMph: 3,
  lightWindMph: 10,
  /** Gusts from here up to `windyGustMph` are breezy. */
  breezyGustMph: 20,
  /** The 24-hour detail mentions feels-like when it is this far beyond the temperature. */
  notableFeelsLikeF: 5,
  /** Days after a ten-day change searched for the coldest low or warmest high. */
  changeExtremeDays: 4,
  /** Days after today searched for a large swing in the highs or lows. */
  swingDays: 5,
  /** Lows below this are bitterly cold nights; at or above `warmLowF`, hot nights. */
  coldLowF: 15,
  warmLowF: 65,
  maxDayNoteFacts: 2,
  maxNext24HoursFacts: 4,
  maximumDays: 10,
  maximumHours: 24,
  /** Snow amounts below this round to zero at display precision. */
  snowThresholdIn: 0.05,
  rainThresholdIn: 0.005
} as const;

export function temperatureCharacter(f: number): TemperatureCharacter {
  if (f < RULES.coldFromF) return 'veryCold';
  if (f < RULES.mildFromF) return 'cold';
  if (f < RULES.warmFromF) return 'mild';
  if (f < RULES.hotFromF) return 'warm';
  return 'hot';
}
