// Forecast payloads for the outlook tests, as the iOS app's ForecastFixtures.

import { outlookPeriod } from './index';
import type { OutlookPeriod } from './types';

export const DENVER = 'America/Denver';

/** A local time at the station (December, UTC−7). */
export function local(day: number, hour: number, minute = 0): Date {
  return new Date(Date.UTC(2026, 11, day, hour + 7, minute));
}

/** 3 PM at the station on Thursday, December 17, 2026, when the real payloads were fetched. */
export const NOW = new Date('2026-12-17T22:00:00Z');

export const addHours = (date: Date, hours: number) => new Date(date.getTime() + hours * 3600_000);

type DailyRow = [string, number, number, number, number, number, number, number, number, number, number, string, string];
type HourlyRow = [string, number, number, number, number, number, number, number, number, string, string];

/**
 * suncrestweather.com station 1, `GetForecast` daily, fetched 2026-12-17 (updated 18:44Z).
 * time, high, low, feels-like low, pop, precipitation, snow, ice, wind, gust, direction, weather, code.
 */
export const DAILY_ROWS: DailyRow[] = [
  ['2026-12-17T19:00:00Z', 34, 22, 15, 0, 0, 0, 0, 3, 6, 340, 'Mostly Sunny', '::FW'],
  ['2026-12-18T19:00:00Z', 38, 31, 23, 0, 0, 0, 0, 5, 10, 166, 'Partly Cloudy', '::SC'],
  ['2026-12-19T19:00:00Z', 43, 37, 28, 0, 0, 0, 0, 7, 19, 160, 'Partly Cloudy', '::SC'],
  ['2026-12-20T19:00:00Z', 44, 29, 19, 30, 0.07, 0.57, 0, 16, 26, 158, 'Windy with Snow', 'D:L:S'],
  ['2026-12-21T19:00:00Z', 28, 17, 7, 81, 0.23, 2.76, 0, 13, 13, 320, 'Partly Cloudy with Scattered Snow Showers', 'L:L:S'],
  ['2026-12-22T19:00:00Z', 18, 12, 3, 55, 0.12, 1.8, 0, 8, 9, 307, 'Partly Cloudy with Scattered Snow Showers', 'C:L:S'],
  ['2026-12-23T19:00:00Z', 22, 13, -1, 40, 0.01, 0, 0, 6, 13, 279, 'Partly Cloudy with Snow Showers', ':VL:SW'],
  ['2026-12-24T19:00:00Z', 31, 23, 9, 40, 0, 0, 0, 9, 19, 188, 'Partly Cloudy with Snow Showers', ':VL:SW'],
  ['2026-12-25T19:00:00Z', 35, 28, 17, 0, 0, 0, 0, 9, 16, 198, 'Partly Cloudy', '::SC'],
  ['2026-12-26T19:00:00Z', 38, 32, 21, 0, 0, 0, 0, 8, 18, 189, 'Partly Cloudy', '::SC']
];

/** The same call, hourly: time, temp, feels-like, pop, precipitation, snow, wind, gust, direction, weather, code. */
export const HOURLY_ROWS: HourlyRow[] = [
  ['2026-12-17T22:00:00Z', 34, 30, 0, 0, 0, 4, 4, 322, 'Partly Cloudy', '::SC'],
  ['2026-12-17T23:00:00Z', 31, 28, 0, 0, 0, 4, 4, 322, 'Partly Cloudy', '::SC'],
  ['2026-12-18T00:00:00Z', 29, 24, 0, 0, 0, 4, 4, 326, 'Mostly Sunny', '::FW'],
  ['2026-12-18T01:00:00Z', 27, 22, 0, 0, 0, 4, 4, 326, 'Mostly Clear', '::FW'],
  ['2026-12-18T02:00:00Z', 27, 22, 0, 0, 0, 4, 4, 326, 'Mostly Clear', '::FW'],
  ['2026-12-18T03:00:00Z', 26, 21, 0, 0, 0, 4, 4, 331, 'Mostly Clear', '::FW'],
  ['2026-12-18T04:00:00Z', 26, 21, 0, 0, 0, 4, 4, 331, 'Mostly Clear', '::FW'],
  ['2026-12-18T05:00:00Z', 26, 21, 0, 0, 0, 4, 4, 331, 'Mostly Clear', '::FW'],
  ['2026-12-18T06:00:00Z', 26, 26, 0, 0, 0, 3, 3, 251, 'Partly Cloudy', '::SC'],
  ['2026-12-18T07:00:00Z', 26, 26, 0, 0, 0, 3, 3, 251, 'Partly Cloudy', '::SC'],
  ['2026-12-18T08:00:00Z', 26, 26, 0, 0, 0, 3, 3, 251, 'Partly Cloudy', '::SC'],
  ['2026-12-18T09:00:00Z', 26, 21, 0, 0, 0, 4, 4, 204, 'Partly Cloudy', '::SC'],
  ['2026-12-18T10:00:00Z', 26, 21, 0, 0, 0, 4, 4, 204, 'Partly Cloudy', '::SC'],
  ['2026-12-18T11:00:00Z', 26, 21, 0, 0, 0, 4, 4, 204, 'Partly Cloudy', '::SC'],
  ['2026-12-18T12:00:00Z', 25, 18, 0, 0, 0, 5, 5, 108, 'Mostly Clear', '::FW'],
  ['2026-12-18T13:00:00Z', 25, 19, 0, 0, 0, 5, 5, 108, 'Mostly Clear', '::FW'],
  ['2026-12-18T14:00:00Z', 25, 19, 0, 0, 0, 5, 5, 108, 'Mostly Clear', '::FW'],
  ['2026-12-18T15:00:00Z', 25, 18, 0, 0, 0, 6, 6, 128, 'Mostly Sunny', '::FW'],
  ['2026-12-18T16:00:00Z', 27, 21, 0, 0, 0, 6, 6, 128, 'Mostly Sunny', '::FW'],
  ['2026-12-18T17:00:00Z', 31, 25, 0, 0, 0, 6, 6, 128, 'Mostly Sunny', '::FW'],
  ['2026-12-18T18:00:00Z', 33, 28, 0, 0, 0, 5, 5, 134, 'Partly Cloudy', '::SC'],
  ['2026-12-18T19:00:00Z', 34, 30, 0, 0, 0, 5, 5, 134, 'Partly Cloudy', '::SC'],
  ['2026-12-18T20:00:00Z', 35, 30, 0, 0, 0, 5, 5, 134, 'Partly Cloudy', '::SC'],
  ['2026-12-18T21:00:00Z', 37, 32, 0, 0, 0, 5, 5, 147, 'Partly Cloudy', '::SC']
];

/** The daily payload as the Forecast tab's day rows give it to the outlook. */
export function realDays(): OutlookPeriod[] {
  return DAILY_ROWS.map(([time, high, low, feels, pop, precip, snow, ice, wind, gust, , , code]) =>
    outlookPeriod({
      time: new Date(time),
      highF: high,
      lowF: low,
      feelsLikeF: feels,
      pop,
      precipitationIn: precip,
      snowIn: snow,
      iceIn: ice,
      windSpeedMph: wind,
      windGustMph: gust,
      weatherCode: code
    })
  );
}

/** The hourly payload as the Forecast tab's hour rows give it to the outlook. */
export function realHours(): OutlookPeriod[] {
  return HOURLY_ROWS.map(([time, temp, feels, pop, precip, snow, wind, gust, , , code]) =>
    outlookPeriod({
      time: new Date(time),
      temperatureF: temp,
      feelsLikeF: feels,
      pop,
      precipitationIn: precip,
      snowIn: snow,
      windSpeedMph: wind,
      windGustMph: gust,
      weatherCode: code
    })
  );
}

/** A day row: the high and low, never an hourly temperature. */
export function dayRow(init: {
  time: Date;
  highF?: number;
  lowF?: number;
  feelsLikeF?: number;
  pop?: number;
  precipitationIn?: number;
  snowIn?: number;
  iceIn?: number;
  windSpeedMph?: number;
  windGustMph?: number;
  weatherCode?: string;
}): OutlookPeriod {
  return outlookPeriod(init);
}

/**
 * The mockups' ten days: mild through Sunday, then Monday 41/18 71% 1.96″ and
 * Tuesday 19/15 71% 1.71″ of snow.
 */
export function mockupDays(): OutlookPeriod[] {
  const day = (
    d: number,
    high: number,
    low: number,
    code: string,
    { pop = 0, snow = 0, precipitation = 0, gust = 10, feelsLike = undefined as number | undefined, wind = 5 } = {}
  ) =>
    dayRow({
      time: local(d, 12),
      highF: high,
      lowF: low,
      feelsLikeF: feelsLike,
      pop,
      precipitationIn: precipitation,
      snowIn: snow,
      windSpeedMph: wind,
      windGustMph: gust,
      weatherCode: code
    });
  return [
    day(17, 34, 22, '::SC'),
    day(18, 36, 22, '::SC'),
    day(19, 43, 32, '::SC'),
    day(20, 44, 37, 'D:L:S', { pop: 10, gust: 26 }),
    day(21, 41, 18, 'C:L:S', { pop: 71, snow: 1.96, precipitation: 0.25, gust: 26, feelsLike: 8, wind: 26 }),
    day(22, 19, 15, 'C:L:S', { pop: 71, snow: 1.71, precipitation: 0.2 }),
    day(23, 20, 11, ':VL:SW', { pop: 40 }),
    day(24, 23, 11, ':VL:SW', { pop: 40 }),
    day(25, 29, 20, '::SC'),
    day(26, 34, 26, '::SC')
  ];
}

/** An hour row, with the iOS fixture's defaults. */
export function hour(
  time: Date,
  temp: number | undefined,
  {
    feelsLike = undefined as number | undefined,
    pop = 0,
    precipitation = 0,
    snow = 0,
    wind = 5 as number | undefined,
    gust = 8 as number | undefined,
    code = '::SC'
  } = {}
): OutlookPeriod {
  return outlookPeriod({
    time,
    temperatureF: temp,
    feelsLikeF: feelsLike,
    pop,
    precipitationIn: precipitation,
    snowIn: snow,
    windSpeedMph: wind,
    windGustMph: gust,
    weatherCode: code
  });
}
