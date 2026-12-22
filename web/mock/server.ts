// A stand-in for the daemon's data API, for `pnpm dev:mock` and the browser tests. It answers
// the same Connect GETs and gRPC-web stream the page sends, with a believable winter day at a
// Colorado station that has its own snow and air-quality stations.
//
// MW_MOCK picks a scenario: `full` (default), `calm` (no alerts, no snow or air station, dry
// forecast) or `down` (every call fails, to see the error page).
import { create, fromBinary, toBinary, type DescMessage, type MessageShape } from '@bufbuild/protobuf';
import { timestampFromMs } from '@bufbuild/protobuf/wkt';
import type { IncomingMessage, ServerResponse } from 'node:http';
import type { Plugin } from 'vite';
import {
  AlertSchema,
  AlmanacRecordSchema,
  AlmanacSchema,
  ForecastPeriodSchema,
  ForecastSchema,
  ForecastSpan,
  GetAlertsResponseSchema,
  GetAlmanacRequestSchema,
  GetForecastRequestSchema,
  GetHistoryRequestSchema,
  HistorySchema,
  ReadingSchema,
  SeriesSchema,
  SiteSchema,
  StepUnit,
  type ForecastPeriod,
  type Reading,
  type Step
} from '../src/gen/data_v2_pb.ts';
import { Unit, ValuesSchema, type Values } from '../src/gen/data_v2_values_pb.ts';

type Scenario = 'full' | 'calm' | 'down';

const WEATHER = 1n;
const SNOW = 2n;
const AIR = 3n;
const TZ = 'America/Denver';
const HOUR = 3_600_000;
const DAY = 24 * HOUR;
const PREFIX = '/modernweather.data.v2.WeatherData/';

/** A repeatable wobble, so the charts look like weather and not noise. */
function wave(t: number, period: number, phase = 0): number {
  return Math.sin((2 * Math.PI * t) / period + phase);
}

/** Denver-local hour of day, near enough for the mock (UTC−7 in winter). */
const localHour = (t: number) => (((t / HOUR - 7) % 24) + 24) % 24;

function weatherAt(t: number) {
  const h = localHour(t);
  const temp = 22 + 9 * Math.sin(((h - 9) / 24) * 2 * Math.PI) + 3 * wave(t, 5.3 * DAY);
  const potential = h > 7.2 && h < 16.8 ? 520 * Math.sin(((h - 7.2) / 9.6) * Math.PI) : 0;
  const wind = Math.max(0, 9 + 5 * wave(t, 7 * HOUR) + 3 * wave(t, 47 * 60_000, 1));
  return {
    outTemp: temp,
    feelsLike: temp - wind * 0.45,
    dewPoint: temp - 9 + 2 * wave(t, 2 * DAY),
    outHumidity: 64 + 14 * wave(t, DAY, 2),
    barometer: 30.02 + 0.18 * wave(t, 3.7 * DAY),
    windSpeed: wind,
    windGust: wind * 1.55 + 2,
    windDir: (((135 + 35 * wave(t, 9 * HOUR) + 20 * wave(t, 23 * 60_000)) % 360) + 360) % 360,
    solarWatts: potential * (0.55 + 0.25 * wave(t, 3 * HOUR)),
    potentialSolarWatts: potential,
    stationBatteryVoltage: 12.9 - 0.25 * Math.max(0, -wave(t, DAY))
  };
}

function snowAt(t: number) {
  const depth = 14 + 4 * Math.max(0, wave(t, 30 * DAY)) + 0.6 * wave(t, 3 * DAY);
  return { snowDepth: depth - 0.4 * Math.max(0, wave(t, 9 * HOUR)), snowDepthCorrected: depth };
}

function airAt(t: number) {
  const pm25 = Math.max(1, 7 + 5 * wave(t, DAY, 4) + 3 * wave(t, 6 * HOUR));
  return {
    pm25,
    extraFloat1: pm25 * 0.7,
    extraFloat2: pm25 * 1.6,
    co2: 520 + 120 * wave(t, DAY, 1),
    extraFloat3: 95 + 40 * wave(t, 11 * HOUR),
    extraFloat4: 8 + 6 * wave(t, 13 * HOUR, 3)
  };
}

const UNITS: Record<string, Unit> = {
  out_temp: Unit.DEG_F, feels_like: Unit.DEG_F, dew_point: Unit.DEG_F, out_humidity: Unit.PERCENT,
  barometer: Unit.IN_HG, wind_speed: Unit.MPH, wind_gust: Unit.MPH, wind_dir: Unit.DEG,
  solar_watts: Unit.W_PER_M2, potential_solar_watts: Unit.W_PER_M2, station_battery_voltage: Unit.V,
  rain_today: Unit.IN, rain_rate: Unit.IN_PER_HOUR, rain_storm_total: Unit.IN, rain_24h: Unit.IN,
  rain_48h: Unit.IN, rain_72h: Unit.IN, rain_incremental: Unit.IN,
  snow_depth: Unit.IN, snow_depth_corrected: Unit.IN, snow_24h: Unit.IN, snow_72h: Unit.IN,
  snow_storm_total: Unit.IN, snow_season_total: Unit.IN, snowfall_rate: Unit.IN_PER_HOUR,
  pm25: Unit.UG_PER_M3, extra_float1: Unit.UG_PER_M3, extra_float2: Unit.UG_PER_M3, co2: Unit.PPM,
  extra_float3: Unit.INDEX, extra_float4: Unit.INDEX
};

const snakeToCamel = (s: string) => s.replace(/_([a-z0-9])/g, (_, c: string) => c.toUpperCase());

function unitsFor(values: Partial<Values>): Record<string, Unit> {
  const out: Record<string, Unit> = {};
  for (const [snake, unit] of Object.entries(UNITS)) {
    if ((values as Record<string, unknown>)[snakeToCamel(snake)] !== undefined) out[snake] = unit;
  }
  return out;
}

function reading(station: bigint, t: number, scenario: Scenario): Reading {
  let v: Partial<Values>;
  if (station === WEATHER) {
    v = {
      ...weatherAt(t),
      rainToday: 0, rainRate: 0, rainStormTotal: 0.42, rain24h: 0, rain48h: 0.08, rain72h: 0.42,
      ...(scenario === 'calm' ? snowAt(t) : {})
    };
  } else if (station === SNOW) {
    v = { ...snowAt(t), snow24h: 2.4, snow72h: 6.8, snowStormTotal: 7.1, snowSeasonTotal: 61.5, snowfallRate: 0.3 };
  } else {
    v = airAt(t);
  }
  return create(ReadingSchema, {
    station,
    time: timestampFromMs(t),
    units: unitsFor(v),
    values: create(ValuesSchema, v as Values)
  });
}

function site(scenario: Scenario) {
  return create(SiteSchema, {
    title: scenario === 'calm' ? 'Lyons Weather' : 'Gold Hill Weather',
    location: { latitude: 40.0636, longitude: -105.4097, altitude: 2524 },
    timezone: TZ,
    utcOffsetMinutes: -420,
    stations: scenario === 'calm' ? { weather: WEATHER } : { weather: WEATHER, snow: SNOW, airQuality: AIR },
    radar: { enabled: true, token: '' },
    units: UNITS
  });
}

const CODES = ['::SC', '::SC', 'C:L:S', '::BK', '::FW', '::CL', '::CL', 'S:L:S', '::OV', '::FW'];
// The server's Weather Icons glyph for each code (mw-types weather_codes.rs).
const GLYPHS: Record<string, string> = { S: '\uf01b', CL: '\uf00d', FW: '\uf00c', SC: '\uf002', BK: '\uf07d', OV: '\uf013' };
const glyph = (coded: string) => GLYPHS[coded.split(':')[2] ?? ''];
const NAMES = ['Mostly Cloudy', 'Mostly Cloudy', 'Light Snow', 'Mostly Cloudy', 'Mostly Sunny', 'Sunny', 'Sunny', 'Snow Showers', 'Cloudy', 'Mostly Sunny'];

function forecast(span: ForecastSpan, scenario: Scenario, now: number) {
  const periods: ForecastPeriod[] = [];
  const dry = scenario === 'calm';
  if (span === ForecastSpan.DAILY) {
    const midnight = Math.floor((now - 7 * HOUR) / DAY) * DAY + 7 * HOUR;
    for (let d = 0; d < 10; d++) {
      const t = midnight + d * DAY;
      const snowy = !dry && (d === 2 || d === 7);
      periods.push(
        create(ForecastPeriodSchema, {
          time: timestampFromMs(t),
          highTemp: 31 + 8 * wave(d, 6) + (d > 4 ? 6 : 0),
          lowTemp: 12 + 6 * wave(d, 6, 1),
          feelsLikeLow: 4 + 6 * wave(d, 6, 1),
          pop: snowy ? 70 : d === 3 ? 20 : 0,
          precipitation: snowy ? 0.31 : d === 3 ? 0.02 : 0,
          snow: snowy ? 3 : 0,
          windSpeed: 12 + 6 * wave(d, 4),
          windGust: 24 + 8 * wave(d, 4),
          windDir: 270,
          weather: dry ? 'Sunny' : NAMES[d],
          weatherCode: dry ? '::CL' : CODES[d],
          icon: glyph(dry ? '::CL' : CODES[d]!)
        })
      );
    }
  } else {
    const start = Math.ceil(now / HOUR) * HOUR;
    for (let i = 0; i < 24; i++) {
      const t = start + i * HOUR;
      const h = localHour(t);
      const snowy = !dry && i >= 14 && i <= 20;
      periods.push(
        create(ForecastPeriodSchema, {
          time: timestampFromMs(t),
          temp: weatherAt(t).outTemp,
          feelsLikeLow: weatherAt(t).feelsLike,
          pop: snowy ? 60 : 0,
          precipitation: snowy ? 0.03 : 0,
          snow: snowy ? 0.3 : 0,
          windSpeed: weatherAt(t).windSpeed,
          windGust: weatherAt(t).windGust,
          windDir: weatherAt(t).windDir,
          weather: snowy ? 'Light Snow' : h > 7 && h < 17 ? 'Partly Cloudy' : 'Clear',
          weatherCode: snowy ? 'C:L:S' : h > 7 && h < 17 ? '::SC' : '::CL',
          icon: glyph(snowy ? 'C:L:S' : h > 7 && h < 17 ? '::SC' : '::CL')
        })
      );
    }
  }
  return create(ForecastSchema, {
    station: WEATHER,
    updated: timestampFromMs(now - 23 * 60_000),
    units: {
      high_temp: Unit.DEG_F, low_temp: Unit.DEG_F, temp: Unit.DEG_F, feels_like_low: Unit.DEG_F,
      precipitation: Unit.IN, ice: Unit.IN, snow: Unit.IN, wind_speed: Unit.MPH, wind_gust: Unit.MPH
    },
    periods
  });
}

function alerts(scenario: Scenario, now: number) {
  if (scenario === 'calm') return create(GetAlertsResponseSchema, { station: WEATHER });
  const office = 'National Weather Service Boulder CO';
  return create(GetAlertsResponseSchema, {
    station: WEATHER,
    alerts: [
      create(AlertSchema, {
        id: 'ww-1',
        level: 'advisory',
        name: 'Winter Weather Advisory',
        beginsAt: timestampFromMs(now + 14 * HOUR),
        expiresAt: timestampFromMs(now + 38 * HOUR),
        issuedAt: timestampFromMs(now - 2 * HOUR),
        office,
        summary: 'Snow expected above 8000 feet.',
        sections: {
          what: 'Snow expected. Total snow accumulations of 4 to 8 inches.',
          where: 'The Front Range foothills above 8000 feet, including Gold Hill and Nederland.',
          when: 'From 5 AM Tuesday to 5 AM Wednesday.',
          impacts: 'Plan on slippery road conditions. The hazardous conditions could impact the Tuesday morning commute.',
          actions: 'Slow down and use caution while traveling.\n\nThe latest road conditions can be obtained by calling 5 1 1.'
        },
        fullText: '...WINTER WEATHER ADVISORY IN EFFECT FROM 5 AM TUESDAY TO 5 AM MST WEDNESDAY...\n\n* WHAT...Snow expected. Total snow accumulations of 4 to 8 inches.\n\n* WHERE...The Front Range foothills above 8000 feet.\n\n* WHEN...From 5 AM Tuesday to 5 AM Wednesday.'
      }),
      create(AlertSchema, {
        id: 'hw-1',
        level: 'warning',
        name: 'High Wind Warning',
        beginsAt: timestampFromMs(now - 3 * HOUR),
        expiresAt: timestampFromMs(now + 9 * HOUR),
        issuedAt: timestampFromMs(now - 5 * HOUR),
        office,
        summary: 'West winds 25 to 40 mph with gusts up to 80 mph.\n\nDamaging winds could blow down trees and power lines.',
        fullText: '...HIGH WIND WARNING REMAINS IN EFFECT UNTIL 6 PM MST THIS EVENING...'
      })
    ]
  });
}

function almanac(station: bigint, now: number) {
  const at = (days: number) => timestampFromMs(now - days * DAY);
  const r = (value: number, days: number, windDir?: number) => create(AlmanacRecordSchema, { value, time: at(days), windDir });
  const records: Record<string, MessageShape<typeof AlmanacRecordSchema>> =
    station === AIR
      ? { high_pm25: r(48.2, 410), high_pm10_in: r(91, 410), high_co2: r(1240, 120), high_tvoc: r(388, 40), high_aqi_pm25: r(132, 410) }
      : {
          high_temp: r(94.1, 520), low_temp: r(-21.4, 690), high_wind_speed: r(61.3, 330, 280),
          max_rain_hour: r(1.12, 480), max_rain_day: r(2.86, 480), low_barometer: r(29.12, 300),
          high_solar: r(1112, 560), low_humidity: r(4, 600), deepest_snow: r(41, 280),
          max_snow_hour: r(3.2, 280), max_snow_day: r(22, 281)
        };
  const unitFor: Record<string, Unit> = {
    high_temp: Unit.DEG_F, low_temp: Unit.DEG_F, high_wind_speed: Unit.MPH, max_rain_hour: Unit.IN,
    max_rain_day: Unit.IN, low_barometer: Unit.IN_HG, high_solar: Unit.W_PER_M2, low_humidity: Unit.PERCENT,
    deepest_snow: Unit.IN, max_snow_hour: Unit.IN, max_snow_day: Unit.IN, high_pm25: Unit.UG_PER_M3,
    high_pm10_in: Unit.UG_PER_M3, high_co2: Unit.PPM, high_tvoc: Unit.INDEX, high_aqi_pm25: Unit.AQI
  };
  const midnight = Math.floor((now - 7 * HOUR) / DAY) * DAY + 7 * HOUR;
  return create(AlmanacSchema, {
    station,
    units: Object.fromEntries(Object.keys(records).map((k) => [k, unitFor[k]!])),
    sunrise: timestampFromMs(midnight + 7.2 * HOUR),
    sunset: timestampFromMs(midnight + 16.65 * HOUR),
    moonPhase: 'Waxing Gibbous',
    moonIllumination: 0.78,
    moonAgeDays: 10.4,
    moonCrescentAngle: -30,
    records
  });
}

function stepMs(s: Step | undefined, fallback: number): number {
  if (!s) return fallback;
  const unit = s.unit === StepUnit.MINUTE ? 60_000 : s.unit === StepUnit.HOUR ? HOUR : DAY;
  return s.count * unit;
}

function history(req: MessageShape<typeof GetHistoryRequestSchema>, now: number) {
  const span = stepMs(req.range, DAY);
  const step = req.step ? stepMs(req.step, HOUR) : span <= DAY ? 5 * 60_000 : span <= 7 * DAY ? 30 * 60_000 : span <= 30 * DAY ? 2 * HOUR : DAY;
  const from = Math.floor((now - span) / step) * step;
  const times: number[] = [];
  for (let t = from; t <= now; t += step) times.push(t);
  const sample = (t: number): Record<string, number> => ({
    ...weatherAt(t),
    ...(req.station === SNOW || req.metrics.includes('snow_depth') ? snowAt(t) : {}),
    ...(req.station === AIR ? airAt(t) : {}),
    rainIncremental: Math.max(0, wave(t, 4 * DAY) - 0.85) * (step / HOUR) * 0.08
  });
  const rows = times.map(sample);
  const series: Record<string, MessageShape<typeof SeriesSchema>> = {};
  const units: Record<string, Unit> = {};
  for (const metric of req.metrics) {
    const key = snakeToCamel(metric);
    if (rows[0]?.[key] === undefined) continue;
    const values = rows.map((r) => r[key]!);
    // A short gap a third of the way along, as a dropped connection would leave.
    const gap = Math.floor(times.length / 3);
    const missing = times.length > 30 ? [gap, gap + 1] : [];
    series[metric] = create(SeriesSchema, {
      mean: values,
      total: metric === 'rain_incremental' ? values : [],
      circularMean: metric === 'wind_dir' ? values : [],
      missing
    });
    units[metric] = UNITS[metric] ?? Unit.UNITLESS;
  }
  return create(HistorySchema, {
    station: req.station,
    from: timestampFromMs(from),
    to: timestampFromMs(now),
    units,
    time: times.map(timestampFromMs),
    series
  });
}

function body(req: IncomingMessage): Promise<Buffer> {
  return new Promise((resolve, reject) => {
    const chunks: Buffer[] = [];
    req.on('data', (c: Buffer) => chunks.push(c));
    req.on('end', () => resolve(Buffer.concat(chunks)));
    req.on('error', reject);
  });
}

function decode<D extends DescMessage>(schema: D, url: URL): MessageShape<D> {
  const message = url.searchParams.get('message') ?? '';
  const bytes = url.searchParams.get('base64') === '1' ? Buffer.from(message, 'base64url') : Buffer.from(message);
  return fromBinary(schema, bytes);
}

function send<D extends DescMessage>(res: ServerResponse, schema: D, msg: MessageShape<D>) {
  res.writeHead(200, { 'content-type': 'application/proto', 'cache-control': 'no-cache' });
  res.end(Buffer.from(toBinary(schema, msg)));
}

function frame(flag: number, payload: Uint8Array): Buffer {
  const head = Buffer.alloc(5);
  head[0] = flag;
  head.writeUInt32BE(payload.length, 1);
  return Buffer.concat([head, Buffer.from(payload)]);
}

async function watch(req: IncomingMessage, res: ServerResponse, scenario: Scenario) {
  await body(req);
  res.writeHead(200, { 'content-type': 'application/grpc-web+proto', 'cache-control': 'no-cache' });
  const stations = scenario === 'calm' ? [WEATHER] : [WEATHER, SNOW, AIR];
  const push = () => {
    const now = Date.now();
    for (const s of stations) res.write(frame(0, toBinary(ReadingSchema, reading(s, now, scenario))));
  };
  push();
  const timer = setInterval(push, 3000);
  req.on('close', () => clearInterval(timer));
}

export function mockApi(scenario: Scenario): Plugin {
  return {
    name: 'mw-mock-api',
    configureServer(server) {
      server.middlewares.use(async (req, res, next) => {
        if (!req.url?.startsWith(PREFIX)) return next();
        const url = new URL(req.url, 'http://mock');
        const method = url.pathname.slice(PREFIX.length);
        const now = Date.now();
        if (scenario === 'down') {
          res.writeHead(503, { 'content-type': 'application/json' });
          res.end(JSON.stringify({ code: 'unavailable', message: 'The weather database is not reachable.' }));
          return;
        }
        try {
          switch (method) {
            case 'WatchReadings':
              return await watch(req, res, scenario);
            case 'GetSite':
              return send(res, SiteSchema, site(scenario));
            case 'GetForecast':
              return send(res, ForecastSchema, forecast(decode(GetForecastRequestSchema, url).span, scenario, now));
            case 'GetAlerts':
              return send(res, GetAlertsResponseSchema, alerts(scenario, now));
            case 'GetAlmanac':
              return send(res, AlmanacSchema, almanac(decode(GetAlmanacRequestSchema, url).station, now));
            case 'GetHistory':
              return send(res, HistorySchema, history(decode(GetHistoryRequestSchema, url), now));
            default:
              res.writeHead(501, { 'content-type': 'application/json' });
              res.end(JSON.stringify({ code: 'unimplemented', message: `${method} is not mocked` }));
          }
        } catch (e) {
          res.writeHead(500, { 'content-type': 'application/json' });
          res.end(JSON.stringify({ code: 'internal', message: String(e) }));
        }
      });
    }
  };
}
