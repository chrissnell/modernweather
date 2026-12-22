// Rules shared by the Live card and the Forecast tab's summaries.

import { effectiveCloudCover, CloudCover, type Precipitation } from './codedWeather';
import { localDay } from './calendar';
import {
  RULES,
  type Amount,
  type OutlookConditions,
  type OutlookFact,
  type OutlookPeriod,
  type TemperatureChange
} from './types';
import { timeWord } from './words';

/** The first element with the smallest key, as Swift's `min(by:)`. */
export function minBy<T>(items: readonly T[], key: (item: T) => number): T | undefined {
  let best: T | undefined;
  for (const item of items) if (best === undefined || key(item) < key(best)) best = item;
  return best;
}

/** The first element with the largest key, as Swift's `max(by:)`. */
export function maxBy<T>(items: readonly T[], key: (item: T) => number): T | undefined {
  let best: T | undefined;
  for (const item of items) if (best === undefined || key(item) > key(best)) best = item;
  return best;
}

export function defined<T>(values: readonly (T | undefined)[]): T[] {
  return values.filter((v): v is T => v !== undefined);
}

export const sum = (values: readonly number[]) => values.reduce((a, b) => a + b, 0);

export function mean(values: readonly number[]): number | undefined {
  return values.length === 0 ? undefined : sum(values) / values.length;
}

/** The leading elements while `test` holds. */
export function prefixWhile<T>(items: readonly T[], test: (item: T) => boolean): T[] {
  const end = items.findIndex((item) => !test(item));
  return end === -1 ? [...items] : items.slice(0, end);
}

const byTime = (a: OutlookPeriod, b: OutlookPeriod) => a.time.getTime() - b.time.getTime();

/** Whether the hourly period starting at `start` has not yet ended at `now`. */
const isCurrentOrLater = (start: Date, now: Date) => start.getTime() + RULES.hourlyPeriodMs > now.getTime();

/** The hour now falls in and every hour after it, in order. */
export function fromCurrentHour(hours: readonly OutlookPeriod[], now: Date): OutlookPeriod[] {
  return hours.filter((h) => isCurrentOrLater(h.time, now)).sort(byTime);
}

/** The hour now falls in and the hours after it, at most 24. */
export function next24Hours(hours: readonly OutlookPeriod[], now: Date): OutlookPeriod[] {
  return fromCurrentHour(hours, now).slice(0, RULES.maximumHours);
}

/** Today and the days after it, at most ten. */
export function tenDays(days: readonly OutlookPeriod[], now: Date, timeZone: string): OutlookPeriod[] {
  const today = localDay(now, timeZone);
  return days
    .filter((d) => localDay(d.time, timeZone) >= today)
    .sort(byTime)
    .slice(0, RULES.maximumDays);
}

/** The forecast periods the rules look at, relative to now. */
export interface OutlookForecast {
  /** Hourly periods not yet over, in time order. */
  upcoming: OutlookPeriod[];
  /** The hourly period now falls in, if any. */
  covering?: OutlookPeriod;
  /** Hourly periods starting after now. */
  next: OutlookPeriod[];
  today?: OutlookPeriod;
  tomorrow?: OutlookPeriod;
}

export function outlookForecast(
  hourly: readonly OutlookPeriod[],
  daily: readonly OutlookPeriod[],
  now: Date,
  timeZone: string
): OutlookForecast {
  const upcoming = fromCurrentHour(hourly, now);
  const today = localDay(now, timeZone);
  return {
    upcoming,
    covering: upcoming.find((p) => p.time <= now),
    next: upcoming.filter((p) => p.time > now),
    today: daily.find((p) => localDay(p.time, timeZone) === today),
    tomorrow: daily.find((p) => localDay(p.time, timeZone) === today + 1)
  };
}

export const isUsable = (f: OutlookForecast) =>
  f.upcoming.length > 0 || f.today !== undefined || f.tomorrow !== undefined;

export function isLikelyPrecipitation(period: OutlookPeriod): boolean {
  return period.pop >= RULES.likelyPop && period.weather.precipitation !== 'none';
}

/**
 * The forecast period covering now, when precipitation is likely; otherwise
 * whatever the rain gauge is catching, typed by that period's forecast (a heated
 * gauge measures melted snow), else rain.
 */
export function precipitationNow(current: OutlookConditions | undefined, forecast: OutlookForecast): Precipitation {
  const covering = forecast.covering;
  if (covering && isLikelyPrecipitation(covering)) return covering.weather.precipitation;
  if (current && (current.rainRateInPerHour ?? 0) > 0) {
    const type = covering?.weather.precipitation ?? 'none';
    return type === 'none' ? 'rain' : type;
  }
  return 'none';
}

/** Cloud cover falls 2+ steps to few or clear within 12 hours. */
export function clearingPeriod(
  forecast: OutlookForecast,
  precipitation: Precipitation,
  now: Date
): OutlookPeriod | undefined {
  const reference = forecast.covering ?? forecast.next[0];
  const baseline =
    precipitation !== 'none' ? CloudCover.overcast : reference && effectiveCloudCover(reference.weather);
  if (baseline === undefined) return undefined;
  return forecast.next.find((p) => {
    if (p.time.getTime() > now.getTime() + RULES.clearingWindowMs) return false;
    const cover = effectiveCloudCover(p.weather);
    return cover !== undefined && cover <= CloudCover.few && baseline - cover >= 2;
  });
}

/** Hourly gusts first; tomorrow's daily gust when no hour qualifies (`first` is then undefined). */
export function windyPeriod(
  forecast: OutlookForecast,
  currentGust: number | undefined
): { first?: OutlookPeriod; gust: number } | undefined {
  const qualifies = (gust: number) =>
    gust >= RULES.windyGustMph || (currentGust !== undefined && gust >= currentGust + RULES.windyGustRiseMph);
  const windyHours = forecast.next.filter((p) => p.windGustMph !== undefined && qualifies(p.windGustMph));
  const gusts = defined(windyHours.map((p) => p.windGustMph));
  const first = windyHours[0];
  if (first && gusts.length > 0) return { first, gust: Math.max(...gusts) };
  const tomorrow = forecast.tomorrow?.windGustMph;
  if (tomorrow !== undefined && qualifies(tomorrow)) return { gust: tomorrow };
  return undefined;
}

export function precipitationStarts(
  start: OutlookPeriod,
  forecast: OutlookForecast,
  now: Date,
  timeZone: string
): OutlookFact {
  const type = start.weather.precipitation;
  const from = forecast.next.findIndex((p) => p.time >= start.time);
  const run = prefixWhile(
    from === -1 ? [] : forecast.next.slice(from),
    (p) => p.weather.precipitation !== 'none' && p.pop >= RULES.dryPop
  );
  const total =
    type === 'snow'
      ? sum(run.map((p) => p.snowIn))
      : type === 'rain'
        ? sum(run.map((p) => p.precipitationIn))
        : undefined;
  const fact: OutlookFact = {
    kind: 'precipitationStarts',
    precipitation: type,
    time: timeWord(start.time, now, timeZone),
    chance: Math.round(start.pop)
  };
  if (total !== undefined && total >= RULES.minimumAmountIn) fact.amountIn = total;
  return fact;
}

export function combine(a: Precipitation, b: Precipitation): Precipitation {
  if (a === b || b === 'none') return a;
  if (a === 'none') return b;
  return 'mixed';
}

/** The coded type, or from the amounts when the code has none. */
export function typeOf(period: OutlookPeriod): Precipitation {
  if (period.weather.precipitation !== 'none') return period.weather.precipitation;
  return period.snowIn >= RULES.snowThresholdIn ? 'snow' : 'rain';
}

/**
 * Snow first, then rain; each only when at least `RULES.minimumAmountIn`.
 * `rainIn` is the liquid total, including the snow's water: with snow in a mix
 * it is given as the total (`liquid`), not as rain on top of the snow.
 */
export function amounts(type: Precipitation, snowIn: number, rainIn: number): Amount[] {
  const snow: Amount | undefined = snowIn >= RULES.minimumAmountIn ? { kind: 'snow', inches: snowIn } : undefined;
  const rain: Amount | undefined = rainIn >= RULES.minimumAmountIn ? { kind: 'rain', inches: rainIn } : undefined;
  switch (type) {
    case 'snow':
      return defined([snow]);
    case 'rain':
      return defined([rain]);
    case 'mixed':
      if (!snow) return defined([rain]);
      return defined([snow, rain && { kind: 'liquid', inches: rain.inches }]);
    case 'none':
      return defined([snow ?? rain]);
  }
}

/** The period with the lowest low, if any low is known. */
export function lowest(periods: readonly OutlookPeriod[]): { time: Date; low: number } | undefined {
  const lows = periods.flatMap((p) => (p.lowF === undefined ? [] : [{ time: p.time, low: p.lowF }]));
  return minBy(lows, (l) => l.low);
}

/** The largest change from `reference` to any of `highs`, if 8° or more. */
export function temperatureChange(reference: number, highs: readonly number[]): TemperatureChange | undefined {
  if (highs.length === 0) return undefined;
  const low = Math.min(...highs);
  const high = Math.max(...highs);
  const drop = reference - low;
  const rise = high - reference;
  if (drop >= RULES.temperatureChangeF && drop >= rise) {
    return { trend: 'colder', isLarge: drop >= RULES.largeTemperatureChangeF, highF: low };
  }
  if (rise >= RULES.temperatureChangeF) {
    return { trend: 'warmer', isLarge: rise >= RULES.largeTemperatureChangeF, highF: high };
  }
  return undefined;
}
