// The Forecast tab's summaries (the ten-day and next-24-hour horizons) and the
// day detail note. Like the Live card, the output is structured.

import { clockHour, dayWord, sameTimeWord, timeWord } from './words';
import {
  amounts,
  clearingPeriod,
  combine,
  defined,
  isLikelyPrecipitation,
  lowest,
  maxBy,
  mean,
  minBy,
  next24Hours,
  outlookForecast,
  precipitationNow,
  precipitationStarts,
  prefixWhile,
  sum,
  tenDays,
  temperatureChange,
  typeOf,
  windyPeriod
} from './rules';
import {
  RULES,
  temperatureCharacter,
  type ConditionsFeel,
  type DayNote,
  type DayNoteFact,
  type DaySpell,
  type DayWord,
  type Outlook,
  type OutlookConditions,
  type OutlookFact,
  type OutlookPeriod,
  type OutlookPhrase,
  type SwingFeel,
  type TemperatureChange,
  type TemperatureSwing,
  type TemperatureTrend,
  type WindWord
} from './types';
import type { Precipitation } from './codedWeather';

interface Swing {
  measure: TemperatureSwing['measure'];
  trend: TemperatureTrend;
  from: number;
  fromIndex: number;
  to: number;
  /** The day it swings to. */
  index: number;
}

const swingSize = (s: Swing) => Math.abs(s.to - s.from);

/** Days `from` through `to`, inclusive. */
const span = <T>(items: readonly T[], from: number, to: number) => items.slice(from, to + 1);

// MARK: Ten days

export function tenDayOutlook(
  daily: readonly OutlookPeriod[],
  now: Date,
  timeZone: string
): Outlook | undefined {
  const days = tenDays(daily, now, timeZone);
  const at = (i: number) => days[i] as OutlookPeriod;
  if (days.length === 0) return undefined;
  const day = (i: number) => dayWord(at(i).time, now, timeZone);

  // The first spell: wet days while precipitation is likely; otherwise dry
  // days until precipitation is likely or the high jumps by 8° or more.
  const startsWet = isLikelyPrecipitation(at(0));
  let end = 0;
  while (end + 1 < days.length) {
    const next = at(end + 1);
    if (startsWet) {
      if (!isLikelyPrecipitation(next)) break;
    } else {
      if (isLikelyPrecipitation(next)) break;
      const a = at(end).highF;
      const b = next.highF;
      if (a !== undefined && b !== undefined && Math.abs(b - a) >= RULES.temperatureChangeF) break;
    }
    end += 1;
  }
  const spellDays = span(days, 0, end);
  const spellHighs = defined(spellDays.map((d) => d.highF));
  let kind: DaySpell['kind'];
  if (startsWet) {
    kind = { dry: false, precipitation: spellDays.map((d) => d.weather.precipitation).reduce(combine, 'none') };
  } else {
    const m = mean(spellHighs);
    kind = m === undefined ? { dry: true } : { dry: true, character: temperatureCharacter(m) };
  }
  const coversForecast = end === days.length - 1;
  const swing = temperatureSwing(days);
  const spell: DaySpell = { kind, through: day(end), dayCount: end + 1, coversForecast };
  if (startsWet && swing && swing.index <= end) {
    // The day's high picks "milder" or "warmer" wording, as for any change.
    spell.temperature = { trend: swing.trend, isLarge: true, highF: at(swing.index).highF ?? swing.to };
  }
  const headline: OutlookPhrase[] = [{ kind: 'spell', spell }];
  const facts: OutlookFact[] = [];

  // What follows the first spell: the largest change in the next two days' highs.
  const next = end + 1;
  const nextTwo = span(days, next, Math.min(next + 1, days.length - 1));
  const lastHigh = [...spellDays].reverse().find((d) => d.highF !== undefined)?.highF;
  const change =
    coversForecast || lastHigh === undefined
      ? undefined
      : temperatureChange(lastHigh, defined(nextTwo.map((d) => d.highF)));
  // The swing, unless the headline's change already calls it "much" colder
  // or warmer and there's no cold snap, heat or relief to name.
  let swingFact: OutlookFact | undefined;
  if (swing) {
    const detail = swingDetail(swing, days, now, timeZone);
    if (!(change && change.isLarge && change.trend === detail.trend && detail.feel === undefined)) {
      swingFact = { kind: 'temperatureSwing', swing: detail };
    }
  }
  // In a dry spell, a swing in the highs within it says more than their range.
  const swingInSpell = swingFact !== undefined && swing?.measure === 'highs' && swing.index <= end;

  if (kind.dry && !swingInSpell && spellHighs.length > 0) {
    facts.push({
      kind: 'highs',
      lowestF: Math.min(...spellHighs),
      highestF: Math.max(...spellHighs),
      through: day(end)
    });
  }
  if (startsWet) facts.push(precipitationTotal(days, 0, end, now, timeZone));

  if (!coversForecast) {
    const precipitation: Precipitation = startsWet
      ? 'none'
      : (nextTwo.find(isLikelyPrecipitation)?.weather.precipitation ?? 'none');
    const drying = startsWet && !isLikelyPrecipitation(at(next));
    if (precipitation !== 'none' || drying || change) {
      const phrase: OutlookPhrase = { kind: 'change', precipitation, drying };
      if (change) phrase.temperature = change;
      headline.push(phrase);
    }
    if (!startsWet) {
      const wetStart = days.findIndex((d, i) => i > end && isLikelyPrecipitation(d));
      if (wetStart !== -1) {
        let wetEnd = wetStart;
        while (wetEnd + 1 < days.length && isLikelyPrecipitation(at(wetEnd + 1))) wetEnd += 1;
        facts.push(precipitationTotal(days, wetStart, wetEnd, now, timeZone));
      }
    }
  }
  if (swingFact) facts.push(swingFact);

  // The extreme after the change, unless the swing already gives it: a colder
  // swing gives the lows, a warmer swing in the highs the highs.
  const swingGivesExtreme =
    swingFact !== undefined && swing !== undefined && (swing.trend === 'colder' || swing.measure === 'highs');
  if (change && (!swingGivesExtreme || change.trend !== swing?.trend)) {
    const after = span(days, next, Math.min(next + RULES.changeExtremeDays - 1, days.length - 1));
    if (change.trend === 'colder') {
      const coldest = lowest(after);
      if (coldest) facts.push({ kind: 'lowsNear', f: coldest.low, day: dayWord(coldest.time, now, timeZone) });
    } else {
      const highs = after.flatMap((p) => (p.highF === undefined ? [] : [{ time: p.time, high: p.highF }]));
      const warmest = maxBy(highs, (h) => h.high);
      if (warmest) facts.push({ kind: 'highsNear', f: warmest.high, day: dayWord(warmest.time, now, timeZone) });
    }
  } else if (coversForecast && kind.dry && !swingFact) {
    const coldest = lowest(days);
    if (coldest) facts.push({ kind: 'lowsNear', f: coldest.low, day: dayWord(coldest.time, now, timeZone) });
  }

  return { headline, detail: facts.slice(0, RULES.maxDetailFacts) };
}

/**
 * The largest swing (`RULES.largeTemperatureChangeF` or more) in the highs or the
 * lows, from a peak or trough to a later day, from today through `RULES.swingDays`
 * days on. On a tie the highs win.
 */
function temperatureSwing(days: readonly OutlookPeriod[]): Swing | undefined {
  const window = days.slice(0, RULES.swingDays + 1);
  const values = (pick: (d: OutlookPeriod) => number | undefined) =>
    window.flatMap((d, index) => {
      const value = pick(d);
      return value === undefined ? [] : [{ index, value }];
    });
  const highs = largestSwing(values((d) => d.highF), 'highs');
  const lows = largestSwing(values((d) => d.lowF), 'lows');
  if (!lows) return highs;
  if (!highs) return lows;
  return swingSize(lows) > swingSize(highs) ? lows : highs;
}

function largestSwing(values: { index: number; value: number }[], measure: Swing['measure']): Swing | undefined {
  let best: Swing | undefined;
  values.forEach((later, j) => {
    for (const earlier of values.slice(0, j)) {
      const size = Math.abs(later.value - earlier.value);
      if (size < RULES.largeTemperatureChangeF || size <= (best ? swingSize(best) : 0)) continue;
      best = {
        measure,
        trend: later.value < earlier.value ? 'colder' : 'warmer',
        from: earlier.value,
        fromIndex: earlier.index,
        to: later.value,
        index: later.index
      };
    }
  });
  return best;
}

function swingDetail(swing: Swing, days: readonly OutlookPeriod[], now: Date, timeZone: string): TemperatureSwing {
  // Highs judge cold by "below freezing" and heat at 80°; lows by bitter and hot nights.
  const [cold, hot] =
    swing.measure === 'highs' ? [RULES.mildFromF, RULES.hotFromF] : [RULES.coldLowF, RULES.warmLowF];
  let feel: SwingFeel | undefined;
  if (swing.trend === 'colder') {
    if (swing.from >= hot) feel = 'reliefFromHeat';
    else if (swing.to < cold) feel = 'coldSnap';
  } else {
    if (swing.from < cold) feel = 'reliefFromCold';
    else if (swing.to >= hot) feel = 'heatBuilding';
  }
  const day = (i: number) => dayWord((days[i] as OutlookPeriod).time, now, timeZone);
  const detail: TemperatureSwing = {
    measure: swing.measure,
    trend: swing.trend,
    fromF: swing.from,
    fromDay: day(swing.fromIndex),
    toF: swing.to,
    toDay: day(swing.index)
  };
  if (feel) detail.feel = feel;
  if (swing.measure === 'highs' && swing.trend === 'colder') {
    const low = lowest(span(days, swing.fromIndex + 1, Math.min(swing.index + 1, days.length - 1)));
    if (low) {
      detail.lowF = low.low;
      detail.lowDay = dayWord(low.time, now, timeZone);
    }
  }
  return detail;
}

function precipitationTotal(
  days: readonly OutlookPeriod[],
  from: number,
  to: number,
  now: Date,
  timeZone: string
): OutlookFact {
  const run = span(days, from, to);
  const type = run.map((d) => d.weather.precipitation).reduce(combine, 'none');
  const word = (i: number): DayWord => dayWord((days[i] as OutlookPeriod).time, now, timeZone);
  return {
    kind: 'precipitationTotal',
    precipitation: type,
    amounts: amounts(type, sum(run.map((d) => d.snowIn)), sum(run.map((d) => d.precipitationIn))),
    from: word(from),
    to: word(to)
  };
}

// MARK: Next 24 hours

export function next24HoursOutlook(
  hourly: readonly OutlookPeriod[],
  current: OutlookConditions | undefined,
  now: Date,
  timeZone: string
): Outlook | undefined {
  const word = (date: Date) => timeWord(date, now, timeZone);
  const upcoming = next24Hours(hourly, now);
  const first = upcoming[0];
  if (!first) return undefined;
  const forecast = outlookForecast(upcoming, [], now, timeZone);
  const precipitation = precipitationNow(current, forecast);

  const headline: OutlookPhrase[] = [];
  const facts: OutlookFact[] = [];
  let precipitationExpected = precipitation !== 'none';

  if (precipitation !== 'none') {
    const nextThree = forecast.next.slice(0, 3);
    const start = nextThree[0];
    if (start && nextThree.every((p) => p.pop < RULES.dryPop)) {
      headline.push({ kind: 'precipitationTaperingOff', precipitation, time: word(start.time) });
    }
    const end = forecast.next.find((p) => p.weather.precipitation === 'none' || p.pop < RULES.dryPop);
    if (end) facts.push({ kind: 'precipitationEnds', precipitation, time: word(end.time) });
  } else {
    const movingIn = forecast.next.find(isLikelyPrecipitation);
    if (movingIn) {
      precipitationExpected = true;
      headline.push({
        kind: 'precipitationMovingIn',
        precipitation: movingIn.weather.precipitation,
        time: word(movingIn.time)
      });
      facts.push(precipitationStarts(movingIn, forecast, now, timeZone));
    }
  }

  if (headline.length === 0) headline.push(conditions(upcoming, now, timeZone));

  // A front: the temperature a day on differs from now's by a large change.
  // Comparing the same time of day leaves out the daily rise and fall.
  const known = defined(upcoming.map((p) => p.temperatureF));
  const startTemperature = known[0];
  const endTemperature = known[known.length - 1];
  if (startTemperature !== undefined && endTemperature !== undefined && known.length > 1) {
    const change = temperatureChange(startTemperature, [endTemperature]);
    if (change?.isLarge) headline.push({ kind: 'change', precipitation: 'none', drying: false, temperature: change });
  }
  const windy = windyPeriod(forecast, current?.windGustMph);
  if (windy?.first) {
    headline.push({ kind: 'gettingWindy', time: word(windy.first.time), gustMph: windy.gust });
  } else {
    const clearing = clearingPeriod(forecast, precipitation, now);
    if (clearing) headline.push({ kind: 'clearing', time: word(clearing.time) });
  }

  // Temperatures: the first extreme still to come, then the feels-like extreme.
  const temperatures = upcoming.flatMap((p) =>
    p.temperatureF === undefined ? [] : [{ time: p.time, value: p.temperatureF }]
  );
  const high = maxBy(temperatures, (t) => t.value);
  const low = minBy(temperatures, (t) => t.value);
  if (high && low) {
    const extremes = [
      { at: high, isHigh: true },
      { at: low, isHigh: false }
    ].filter((e) => e.at.time > first.time);
    const nextExtreme = minBy(extremes, (e) => e.at.time.getTime());
    if (nextExtreme) {
      const hour = clockHour(nextExtreme.at.time, timeZone);
      facts.push({ kind: nextExtreme.isHigh ? 'upTo' : 'downTo', f: nextExtreme.at.value, hour });
    }
    const feels = upcoming.flatMap((p) =>
      p.feelsLikeF === undefined ? [] : [{ time: p.time, value: p.feelsLikeF }]
    );
    const chill = minBy(feels, (f) => f.value);
    const heat = maxBy(feels, (f) => f.value);
    if (chill && chill.value <= low.value - RULES.notableFeelsLikeF) {
      facts.push({ kind: 'feelsLike', f: chill.value, hour: clockHour(chill.time, timeZone) });
    } else if (heat && heat.value >= high.value + RULES.notableFeelsLikeF) {
      facts.push({ kind: 'feelsLike', f: heat.value, hour: clockHour(heat.time, timeZone) });
    }
  }

  const speeds = defined(upcoming.map((p) => p.windSpeedMph));
  const gustValues = defined(upcoming.map((p) => p.windGustMph));
  const gust = gustValues.length > 0 ? Math.max(...gustValues) : undefined;
  if (speeds.length > 0 || gust !== undefined) {
    const speed = speeds.length > 0 ? Math.max(...speeds) : 0;
    const gusts = gust ?? speed;
    let wind: WindWord;
    if (gusts >= RULES.windyGustMph) wind = 'windy';
    else if (gusts >= RULES.breezyGustMph) wind = 'breezy';
    else if (Math.max(speed, gusts) < RULES.calmMph) wind = 'calm';
    else if (speed < RULES.lightWindMph) wind = 'light';
    else wind = 'breezy';
    const fact: OutlookFact = { kind: 'wind', word: wind };
    if (gust !== undefined && gust >= RULES.breezyGustMph) fact.gustMph = gust;
    facts.push(fact);
  }
  if (!precipitationExpected && upcoming.every((p) => p.pop < RULES.dryPop)) {
    facts.push({ kind: 'noPrecipitation' });
  }

  return {
    headline: headline.slice(0, RULES.maxHeadlinePhrases),
    detail: facts.slice(0, RULES.maxNext24HoursFacts)
  };
}

/** The sky and temperature for the rest of the current part of the day. */
function conditions(upcoming: readonly OutlookPeriod[], now: Date, timeZone: string): OutlookPhrase {
  const first = upcoming[0] as OutlookPeriod;
  const partOf = (p: OutlookPeriod) => timeWord(p.time > now ? p.time : now, now, timeZone);
  const part = partOf(first);
  const hours = prefixWhile(upcoming, (p) => sameTimeWord(partOf(p), part));
  const temperatures = defined(hours.map((p) => p.temperatureF));
  let feel: ConditionsFeel | undefined;
  if (temperatures.length > 0) {
    const low = Math.min(...temperatures);
    const high = Math.max(...temperatures);
    const freezing = RULES.freezingF;
    if (low > freezing + RULES.freezingNearbyF || high < freezing - RULES.freezingNearbyF) {
      feel = { character: temperatureCharacter(high) };
    } else if (low > freezing) feel = 'aboveFreezing';
    else if (high <= freezing) feel = 'belowFreezing';
    else feel = 'nearFreezing';
  }
  const night =
    typeof part === 'string'
      ? part === 'thisEvening' || part === 'tonight' || part === 'overnight' || part === 'tomorrowNight'
      : part.night;
  const phrase: OutlookPhrase = { kind: 'conditions', weather: first.weather, night, time: part };
  if (feel) phrase.feel = feel;
  return phrase;
}

// MARK: Day note

/**
 * The detail sheet's note for `day`, compared with `next` (the following day):
 * precipitation, ice, the change in the highs, then gusts; at most two.
 */
export function dayNote(day: OutlookPeriod, next?: OutlookPeriod): DayNote {
  const facts: DayNoteFact[] = [];
  const type = typeOf(day);
  const found = amounts(type, day.snowIn, day.precipitationIn);
  if (found.length > 0 || isLikelyPrecipitation(day)) {
    facts.push({ kind: 'precipitation', precipitation: type, amounts: found });
  } else if (day.pop >= RULES.dryPop) {
    facts.push({ kind: 'chance', precipitation: type, chance: Math.round(day.pop) });
  }
  if (day.iceIn >= RULES.rainThresholdIn) facts.push({ kind: 'ice', inches: day.iceIn });
  const change: TemperatureChange | undefined =
    day.highF !== undefined && next?.highF !== undefined ? temperatureChange(day.highF, [next.highF]) : undefined;
  if (change) facts.push({ kind: 'turning', change });
  if (day.windGustMph !== undefined && day.windGustMph >= RULES.windyGustMph) {
    facts.push({ kind: 'gusts', mph: day.windGustMph });
  }
  if (facts.length === 0) facts.push({ kind: 'dry' });
  return { facts: facts.slice(0, RULES.maxDayNoteFacts) };
}
