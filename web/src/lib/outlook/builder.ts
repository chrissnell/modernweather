// The outlook's rules: picks the headline phrases and the detail facts from
// the forecast, the current reading and the pressure tendency. Output is
// structured; the renderer turns it into text.

import { next24HoursOutlook, tenDayOutlook } from './forecastOutlook';
import {
  clearingPeriod,
  defined,
  isLikelyPrecipitation,
  isUsable,
  maxBy,
  minBy,
  outlookForecast,
  precipitationNow,
  precipitationStarts,
  windyPeriod
} from './rules';
import {
  pressureKind,
  RULES,
  type Horizon,
  type Outlook,
  type OutlookConditions,
  type OutlookFact,
  type OutlookPeriod,
  type OutlookPhrase,
  type PressureTendency,
  type TemperatureTrend,
  type TimeWord
} from './types';
import { timeWord } from './words';

export interface OutlookInput {
  hourly?: readonly OutlookPeriod[];
  daily?: readonly OutlookPeriod[];
  current?: OutlookConditions;
  pressure?: PressureTendency;
  now: Date;
  /** Defaults to the Live card. */
  horizon?: Horizon;
}

/**
 * Live: undefined when there is neither a usable forecast nor a pressure tendency.
 * Ten days and 24 hours: undefined when there is no day or no hour to describe.
 */
export function buildOutlook(input: OutlookInput, timeZone: string): Outlook | undefined {
  const { hourly = [], daily = [], current, pressure, now, horizon = 'live' } = input;
  switch (horizon) {
    case 'live':
      return liveOutlook(hourly, daily, current, pressure, now, timeZone);
    case 'tenDay':
      return tenDayOutlook(daily, now, timeZone);
    case 'next24Hours':
      return next24HoursOutlook(hourly, current, now, timeZone);
  }
}

function liveOutlook(
  hourly: readonly OutlookPeriod[],
  daily: readonly OutlookPeriod[],
  current: OutlookConditions | undefined,
  pressure: PressureTendency | undefined,
  now: Date,
  timeZone: string
): Outlook | undefined {
  const word = (date: Date) => timeWord(date, now, timeZone);
  const forecast = outlookForecast(hourly, daily, now, timeZone);
  if (!isUsable(forecast)) {
    if (!pressure) return undefined;
    const tendency = pressureKind(pressure);
    return { headline: [{ kind: 'pressure', tendency }], detail: [{ kind: 'pressureOutlook', tendency }] };
  }

  const currentTemperature = current?.temperatureF ?? defined(forecast.upcoming.map((p) => p.temperatureF))[0];
  const precipitation = precipitationNow(current, forecast);

  // Priority order.
  const phrases: OutlookPhrase[] = [];
  let movingIn: OutlookPeriod | undefined;
  let tapering: OutlookPeriod | undefined;

  if (precipitation === 'none') {
    const window = now.getTime() + RULES.movingInWindowMs;
    movingIn = forecast.next.find((p) => p.time.getTime() <= window && isLikelyPrecipitation(p));
    if (movingIn) {
      phrases.push({
        kind: 'precipitationMovingIn',
        precipitation: movingIn.weather.precipitation,
        time: word(movingIn.time)
      });
    }
  } else {
    const nextThree = forecast.next.slice(0, 3);
    const first = nextThree[0];
    if (first && nextThree.every((p) => p.pop < RULES.dryPop)) {
      tapering = first;
      phrases.push({ kind: 'precipitationTaperingOff', precipitation, time: word(first.time) });
    }
  }

  const clearing = clearingPeriod(forecast, precipitation, now);
  if (clearing) phrases.push({ kind: 'clearing', time: word(clearing.time) });

  const window = now.getTime() + RULES.temperatureWindowMs;
  const temperatures = forecast.next
    .filter((p) => p.time.getTime() <= window)
    .flatMap((p) => (p.temperatureF === undefined ? [] : [{ time: p.time, value: p.temperatureF }]));
  const low = minBy(temperatures, (t) => t.value);
  const high = maxBy(temperatures, (t) => t.value);
  const tomorrowHigh = forecast.tomorrow?.highF;
  const todayHigh = forecast.today?.highF;
  const tomorrowChange =
    tomorrowHigh !== undefined && todayHigh !== undefined ? tomorrowHigh - todayHigh : undefined;

  let colder = tomorrowChange !== undefined && tomorrowChange <= -RULES.temperatureChangeF;
  let warmingUp = false;
  if (currentTemperature !== undefined) {
    if (low && low.value <= currentTemperature - RULES.temperatureChangeF) colder = true;
    if (high && high.value >= currentTemperature + RULES.temperatureChangeF) warmingUp = true;
  }
  const warmerTomorrow = tomorrowChange !== undefined && tomorrowChange >= RULES.temperatureChangeF;
  if (colder) phrases.push({ kind: 'turningColder' });
  if (warmingUp) phrases.push({ kind: 'warmingUp' });
  else if (warmerTomorrow) phrases.push({ kind: 'warmerTomorrow' });

  const windyPeriodFound = windyPeriod(forecast, current?.windGustMph);
  const windy = windyPeriodFound && {
    time: (windyPeriodFound.first ? word(windyPeriodFound.first.time) : 'tomorrow') as TimeWord,
    gust: windyPeriodFound.gust
  };
  if (windy) phrases.push({ kind: 'gettingWindy', time: windy.time, gustMph: windy.gust });

  const headline: OutlookPhrase[] = phrases.length === 0 ? [{ kind: 'littleChange' }] : headlineFrom(phrases);

  // Detail: precipitation, wind, the next temperature extreme, then tomorrow.
  const facts: OutlookFact[] = [];
  if (precipitation !== 'none') {
    const end =
      tapering ?? forecast.next.find((p) => p.weather.precipitation === 'none' || p.pop < RULES.dryPop);
    if (end) facts.push({ kind: 'precipitationEnds', precipitation, time: word(end.time) });
  } else if (movingIn) {
    facts.push(precipitationStarts(movingIn, forecast, now, timeZone));
  }
  if (windy) facts.push({ kind: 'gusts', mph: windy.gust, time: windy.time });
  if (currentTemperature !== undefined && low && high) {
    if (warmingUp || low.value >= currentTemperature) {
      if (high.value > currentTemperature) facts.push({ kind: 'high', f: high.value, time: word(high.time) });
    } else {
      facts.push({ kind: 'low', f: low.value, time: word(low.time) });
    }
  }
  const tomorrow = forecast.tomorrow;
  if (tomorrow && tomorrowHigh !== undefined) {
    let trend: TemperatureTrend | undefined;
    if (tomorrowChange !== undefined) {
      if (tomorrowChange >= RULES.tomorrowTrendF) trend = 'warmer';
      else if (tomorrowChange <= -RULES.tomorrowTrendF) trend = 'colder';
    }
    const fact: OutlookFact = { kind: 'tomorrow', weather: tomorrow.weather, highF: tomorrowHigh };
    if (trend) fact.trend = trend;
    facts.push(fact);
  }

  return { headline, detail: facts.slice(0, RULES.maxDetailFacts) };
}

const isWarmer = (p: OutlookPhrase) => p.kind === 'warmingUp' || p.kind === 'warmerTomorrow';

function contradicts(a: OutlookPhrase, b: OutlookPhrase): boolean {
  return (a.kind === 'turningColder' && isWarmer(b)) || (isWarmer(a) && b.kind === 'turningColder');
}

/** The top phrases, skipping one that contradicts a phrase already chosen ("Turning colder and warmer tomorrow"). */
export function headlineFrom(phrases: readonly OutlookPhrase[]): OutlookPhrase[] {
  const chosen: OutlookPhrase[] = [];
  for (const phrase of phrases) {
    if (chosen.length >= RULES.maxHeadlinePhrases) break;
    if (chosen.some((c) => contradicts(c, phrase))) continue;
    chosen.push(phrase);
  }
  return chosen;
}
