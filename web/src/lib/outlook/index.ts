// The Forecast summary above the ten-day and 24-hour forecasts: the outlook
// built from the protobuf forecast periods and written in the reader's units.

import { timestampDate } from '@bufbuild/protobuf/wkt';
import type { ForecastPeriod } from '../../gen/data_v2_pb';
import { Unit } from '../../gen/data_v2_values_pb';
import { buildOutlook } from './builder';
import { codedWeather } from './codedWeather';
import { renderDetail, renderHeadline } from './renderer';
import type { OutlookPeriod } from './types';
import { toFahrenheit, toInches, toMph, type DisplayUnits } from './units';

export type { DisplayUnits } from './units';
export { US_UNITS, METRIC_UNITS } from './units';

export type ForecastRange = 'tenDays' | 'next24Hours';

export interface ForecastSummary {
  headline: string;
  detail?: string;
}

type Init = Partial<Omit<OutlookPeriod, 'weather'>> & { time: Date; weatherCode?: string };

/** A period with the defaults for anything the forecast did not give. */
export function outlookPeriod({ weatherCode = '', ...init }: Init): OutlookPeriod {
  return { pop: 0, precipitationIn: 0, snowIn: 0, iceIn: 0, ...init, weather: codedWeather(weatherCode) };
}

/**
 * Forecast periods in the outlook's canonical US units. `units` maps each period
 * field (`temp`, `snow`, `wind_speed`, ...) to the unit the server sent it in.
 * Missing values take the iOS mapper's defaults: no precipitation, no wind, the
 * gust from the wind speed, and the feels-like low from the low.
 */
export function toOutlookPeriods(
  range: ForecastRange,
  periods: readonly ForecastPeriod[],
  units: { [key: string]: Unit }
): OutlookPeriod[] {
  const unit = (key: string) => units[key] ?? Unit.UNSPECIFIED;
  const temp = (v: number | undefined, key: string) => (v === undefined ? undefined : toFahrenheit(v, unit(key)));
  const length = (v: number | undefined, key: string) => (v === undefined ? 0 : toInches(v, unit(key)));
  const speed = (v: number | undefined, key: string) => (v === undefined ? undefined : toMph(v, unit(key)));

  return periods.flatMap((p) => {
    if (!p.time) return [];
    const high = temp(p.highTemp, 'high_temp');
    const low = temp(p.lowTemp, 'low_temp');
    const average =
      temp(p.temp, 'temp') ?? (high !== undefined && low !== undefined ? (high + low) / 2 : (high ?? low));
    const feelsLike = temp(p.feelsLikeLow, 'feels_like_low') ?? low ?? average;
    const windSpeed = speed(p.windSpeed, 'wind_speed') ?? 0;
    const shared = {
      time: timestampDate(p.time),
      pop: Math.round(p.pop ?? 0),
      precipitationIn: length(p.precipitation, 'precipitation'),
      snowIn: length(p.snow, 'snow'),
      iceIn: length(p.ice, 'ice'),
      windSpeedMph: windSpeed,
      windGustMph: speed(p.windGust, 'wind_gust') ?? windSpeed,
      weatherCode: p.weatherCode ?? ''
    };
    if (range === 'tenDays') {
      return [outlookPeriod({ ...shared, highF: high, lowF: low, feelsLikeF: feelsLike })];
    }
    return [outlookPeriod({ ...shared, temperatureF: average, feelsLikeF: feelsLike })];
  });
}

/**
 * The summary for the ten days (daily periods) or the next 24 hours (hourly
 * periods): "Snow and much colder through Tuesday, then drier and milder."
 * Undefined when there is no day or hour from now on to describe.
 */
export function forecastSummary(
  range: ForecastRange,
  periods: ForecastPeriod[],
  units: { [key: string]: Unit },
  timeZone: string,
  now: Date,
  display: DisplayUnits
): ForecastSummary | undefined {
  const converted = toOutlookPeriods(range, periods, units);
  const outlook =
    range === 'tenDays'
      ? buildOutlook({ daily: converted, now, horizon: 'tenDay' }, timeZone)
      : buildOutlook({ hourly: converted, now, horizon: 'next24Hours' }, timeZone);
  if (!outlook) return undefined;
  const headline = renderHeadline(outlook);
  if (!headline) return undefined;
  const detail = renderDetail(outlook, display);
  return detail ? { headline, detail } : { headline };
}
