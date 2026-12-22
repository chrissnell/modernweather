import { create } from '@bufbuild/protobuf';
import { timestampFromDate } from '@bufbuild/protobuf/wkt';
import { describe, expect, it } from 'vitest';
import { ForecastPeriodSchema, type ForecastPeriod } from '../../gen/data_v2_pb';
import { Unit } from '../../gen/data_v2_values_pb';
import { buildOutlook } from './builder';
import { forecastSummary, toOutlookPeriods } from './index';
import { DAILY_ROWS, DENVER, HOURLY_ROWS, NOW, realDays } from './testFixtures';
import { METRIC_UNITS, US_UNITS } from './units';

const US_FIELDS: { [key: string]: Unit } = {
  high_temp: Unit.DEG_F,
  low_temp: Unit.DEG_F,
  temp: Unit.DEG_F,
  feels_like_high: Unit.DEG_F,
  feels_like_low: Unit.DEG_F,
  pop: Unit.PERCENT,
  precipitation: Unit.IN,
  ice: Unit.IN,
  snow: Unit.IN,
  wind_speed: Unit.MPH,
  wind_gust: Unit.MPH,
  wind_dir: Unit.DEG
};

// The server's metric preset; snow in millimetres, as stored.
const METRIC_FIELDS: { [key: string]: Unit } = {
  ...US_FIELDS,
  high_temp: Unit.DEG_C,
  low_temp: Unit.DEG_C,
  temp: Unit.DEG_C,
  feels_like_high: Unit.DEG_C,
  feels_like_low: Unit.DEG_C,
  precipitation: Unit.MM,
  ice: Unit.MM,
  snow: Unit.MM,
  wind_speed: Unit.KM_PER_H,
  wind_gust: Unit.KM_PER_H
};

const c = (f: number) => ((f - 32) * 5) / 9;
const mm = (inches: number) => inches * 25.4;
const kmh = (mph: number) => mph * 1.609344;

function daily(metric = false): ForecastPeriod[] {
  const t = metric ? c : (v: number) => v;
  const l = metric ? mm : (v: number) => v;
  const s = metric ? kmh : (v: number) => v;
  return DAILY_ROWS.map(([time, high, low, feels, pop, precip, snow, ice, wind, gust, dir, weather, code]) =>
    create(ForecastPeriodSchema, {
      time: timestampFromDate(new Date(time)),
      highTemp: t(high),
      lowTemp: t(low),
      temp: t((high + low) / 2),
      feelsLikeHigh: t(high),
      feelsLikeLow: t(feels),
      pop,
      precipitation: l(precip),
      snow: l(snow),
      ice: l(ice),
      windSpeed: s(wind),
      windGust: s(gust),
      windDir: dir,
      weather,
      weatherCode: code
    })
  );
}

function hourly(metric = false): ForecastPeriod[] {
  const t = metric ? c : (v: number) => v;
  const l = metric ? mm : (v: number) => v;
  const s = metric ? kmh : (v: number) => v;
  return HOURLY_ROWS.map(([time, temp, feels, pop, precip, snow, wind, gust, dir, weather, code]) =>
    create(ForecastPeriodSchema, {
      time: timestampFromDate(new Date(time)),
      highTemp: t(temp),
      lowTemp: t(temp),
      temp: t(temp),
      feelsLikeHigh: t(feels),
      feelsLikeLow: t(feels),
      pop,
      precipitation: l(precip),
      snow: l(snow),
      windSpeed: s(wind),
      windGust: s(gust),
      windDir: dir,
      weather,
      weatherCode: code
    })
  );
}

describe('forecast summary from the protobuf forecast', () => {
  it('builds the same ten days from the mapped payload', () => {
    const periods = toOutlookPeriods('tenDays', daily(), US_FIELDS);
    expect(buildOutlook({ daily: periods, now: NOW, horizon: 'tenDay' }, DENVER)).toEqual(
      buildOutlook({ daily: realDays(), now: NOW, horizon: 'tenDay' }, DENVER)
    );
  });

  const tenDays = {
    headline: 'Mild through Sunday, then snow and much colder.',
    detail:
      'Highs 34° to 44° through Sunday. About 4–5″ of snow Monday into Tuesday. A sharp cold snap: highs falling from 44° Sunday to 18° Tuesday, lows near 12° Tuesday.'
  };
  const tenDaysMetric = {
    headline: 'Mild through Sunday, then snow and much colder.',
    detail:
      'Highs 1° to 7° through Sunday. About 11–12 cm of snow Monday into Tuesday. A sharp cold snap: highs falling from 7° Sunday to -8° Tuesday, lows near -11° Tuesday.'
  };

  it('summarises the ten days, whatever units the server sent', () => {
    expect(forecastSummary('tenDays', daily(), US_FIELDS, DENVER, NOW, US_UNITS)).toEqual(tenDays);
    expect(forecastSummary('tenDays', daily(true), METRIC_FIELDS, DENVER, NOW, US_UNITS)).toEqual(tenDays);
    expect(forecastSummary('tenDays', daily(true), METRIC_FIELDS, DENVER, NOW, METRIC_UNITS)).toEqual(tenDaysMetric);
  });

  it('summarises the next 24 hours, whatever units the server sent', () => {
    const expected = {
      headline: 'Partly cloudy and near freezing this afternoon.',
      detail: 'Down to 25° around 5 AM, feeling like 18° around 5 AM. Light wind, no precipitation.'
    };
    expect(forecastSummary('next24Hours', hourly(), US_FIELDS, DENVER, NOW, US_UNITS)).toEqual(expected);
    expect(forecastSummary('next24Hours', hourly(true), METRIC_FIELDS, DENVER, NOW, US_UNITS)).toEqual(expected);
  });

  it('is undefined with nothing from now on', () => {
    expect(forecastSummary('tenDays', [], US_FIELDS, DENVER, NOW, US_UNITS)).toBeUndefined();
    expect(forecastSummary('next24Hours', hourly(), US_FIELDS, DENVER, new Date('2026-12-20T00:00:00Z'), US_UNITS)).toBeUndefined();
  });
});
