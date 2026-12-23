import { timestampDate } from '@bufbuild/protobuf/wkt';
import { StationStatus, type Reading, type Station } from '../gen/data_v2_pb';
import { Unit } from '../gen/data_v2_values_pb';
import { camel } from './values';

/**
 * The portal's view of a station, in the shape its plain scripts read: metric keys and
 * unit codes as the registry spells them (`out_temp`, `degC`), so `WeatherUtils.toUs` works.
 */
export interface PortalStation {
  id: number;
  name: string;
  latitude: number | null;
  longitude: number | null;
  enabled: boolean;
  status: 'online' | 'stale' | 'offline';
  lastUpdate: Date | null;
  metrics: string[];
  website: { title: string; url: string } | null;
  weather: Record<string, number> | null;
  units: Record<string, string>;
  labels: Record<string, string>;
}

/** Each unit's registry name, which is also its code in the JSON API. */
export const CODE: Record<Exclude<Unit, Unit.UNSPECIFIED>, string> = {
  [Unit.DEG_F]: 'degF',
  [Unit.DEG_C]: 'degC',
  [Unit.MPH]: 'mph',
  [Unit.KM_PER_H]: 'km/h',
  [Unit.AQI]: 'aqi',
  [Unit.CBAR]: 'cbar',
  [Unit.CODE]: 'code',
  [Unit.COUNT]: 'count',
  [Unit.DEG]: 'deg',
  [Unit.DEGREE_DAYS]: 'degree_days',
  [Unit.IN]: 'in',
  [Unit.IN_HG]: 'inHg',
  [Unit.IN_PER_HOUR]: 'in_per_hour',
  [Unit.INDEX]: 'index',
  [Unit.J_PER_M2]: 'J_per_m2',
  [Unit.MI]: 'mi',
  [Unit.MM]: 'mm',
  [Unit.MS_EPOCH]: 'ms_epoch',
  [Unit.PERCENT]: 'percent',
  [Unit.PPM]: 'ppm',
  [Unit.STATE]: 'state',
  [Unit.TEXT]: 'text',
  [Unit.TIMESTAMP]: 'timestamp',
  [Unit.UG_PER_M3]: 'ug_per_m3',
  [Unit.UNITLESS]: 'unitless',
  [Unit.V]: 'V',
  [Unit.W_PER_M2]: 'W_per_m2',
  [Unit.M_PER_S]: 'm/s',
  [Unit.KN]: 'kn',
  [Unit.H_PA]: 'hPa',
  [Unit.K_PA]: 'kPa',
  [Unit.MM_HG]: 'mmHg',
  [Unit.DEGREE_DAYS_C]: 'degree_days_c',
  [Unit.CM]: 'cm',
  [Unit.MM_PER_HOUR]: 'mm_per_hour',
  [Unit.KM]: 'km',
  [Unit.M]: 'm',
  [Unit.FT]: 'ft',
  [Unit.CM_PER_HOUR]: 'cm_per_hour'
};

const STATUS: Record<StationStatus, PortalStation['status']> = {
  [StationStatus.UNSPECIFIED]: 'offline',
  [StationStatus.ONLINE]: 'online',
  [StationStatus.STALE]: 'stale',
  [StationStatus.OFFLINE]: 'offline'
};

/**
 * `unitLabels` is the catalogue's label by unit code; a unit it lacks shows its code, as
 * the portal always has.
 */
export function toPortalStations(
  stations: Station[],
  readings: Reading[],
  unitLabels: Record<string, string>
): PortalStation[] {
  const byStation = new Map(readings.map((r) => [r.station, r]));
  return stations.map((s) => {
    const reading = byStation.get(s.id);
    const units: Record<string, string> = {};
    const labels: Record<string, string> = {};
    let weather: Record<string, number> | null = null;
    if (reading) {
      weather = {};
      const values = reading.values as Record<string, unknown> | undefined;
      for (const metric of new Set([...s.metrics, ...Object.keys(reading.units)])) {
        const v = values?.[camel(metric)];
        if (typeof v === 'number') weather[metric] = v;
      }
      for (const [metric, unit] of Object.entries(reading.units)) {
        const code = CODE[unit as Exclude<Unit, Unit.UNSPECIFIED>];
        if (!code) continue;
        units[metric] = code;
        labels[metric] = unitLabels[code] ?? code;
      }
    }
    return {
      id: Number(s.id),
      name: s.name,
      latitude: s.location ? s.location.latitude : null,
      longitude: s.location ? s.location.longitude : null,
      enabled: s.enabled,
      status: STATUS[s.status] ?? 'offline',
      lastUpdate: s.lastReading ? timestampDate(s.lastReading) : null,
      metrics: [...s.metrics],
      website: s.website ? { title: s.website.title, url: s.website.url } : null,
      weather,
      units,
      labels
    };
  });
}
