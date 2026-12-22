import { describe, expect, it } from 'vitest';
import { buildOutlook, headlineFrom, type OutlookInput } from './builder';
import { codedWeather } from './codedWeather';
import { outlookPeriod } from './index';
import { renderDetail, renderHeadline, factText } from './renderer';
import { DENVER, local } from './testFixtures';
import type { Outlook, OutlookPeriod, OutlookPhrase, TimeWord } from './types';
import { timeWord } from './words';

interface Hour {
  temp: number;
  code: string;
  pop?: number;
  gust?: number;
  snow?: number;
  rain?: number;
}

function hourly(start: Date, hours: Hour[]): OutlookPeriod[] {
  return hours.map((h, i) =>
    outlookPeriod({
      time: new Date(start.getTime() + i * 3600_000),
      temperatureF: h.temp,
      highF: h.temp,
      lowF: h.temp,
      pop: h.pop ?? 0,
      precipitationIn: h.rain ?? 0,
      snowIn: h.snow ?? 0,
      windGustMph: h.gust ?? 5,
      weatherCode: h.code
    })
  );
}

function day(time: Date, high: number, low: number, code: string, gust = 10, pop = 0): OutlookPeriod {
  return outlookPeriod({
    time,
    temperatureF: (high + low) / 2,
    highF: high,
    lowF: low,
    pop,
    windGustMph: gust,
    weatherCode: code
  });
}

const build = (input: OutlookInput, timeZone = DENVER) => buildOutlook(input, timeZone);

function render(outlook: Outlook | undefined) {
  return outlook && { headline: renderHeadline(outlook), detail: renderDetail(outlook) };
}

describe('outlook builder: spec cases', () => {
  it('snow ending, then clearing and colder (the mockup)', () => {
    const hours: Hour[] = [
      { temp: 27, code: '::OV', pop: 20 }, { temp: 27, code: '::BK', pop: 10 }, // 12, 13
      { temp: 26, code: '::BK' }, { temp: 25, code: '::BK' }, // 14, 15
      { temp: 23, code: '::SC' }, { temp: 20, code: '::SC' }, // 16, 17
      { temp: 17, code: '::SC' }, { temp: 15, code: '::SC' }, // 18, 19
      { temp: 13, code: '::SC' }, { temp: 11, code: '::FW' }, // 20, 21
      { temp: 10, code: '::CL' }, { temp: 9, code: '::CL' }, // 22, 23
      { temp: 9, code: '::CL' }, { temp: 10, code: '::CL' } // 00, 01
    ];
    const outlook = build({
      hourly: hourly(local(17, 11), [{ temp: 28, code: 'L:L:S', pop: 80, snow: 0.2 }, ...hours]),
      daily: [day(local(17, 6), 30, 9, 'L:L:S', 10, 80), day(local(18, 6), 34, 8, '::CL')],
      current: { temperatureF: 28, windGustMph: 10 },
      pressure: { changeHPa: 2.4 },
      now: local(17, 11, 30)
    });

    expect(outlook?.headline).toEqual([
      { kind: 'precipitationTaperingOff', precipitation: 'snow', time: 'thisAfternoon' },
      { kind: 'clearing', time: 'tonight' }
    ]);
    expect(outlook?.detail).toEqual([
      { kind: 'precipitationEnds', precipitation: 'snow', time: 'thisAfternoon' },
      { kind: 'low', f: 9, time: 'tonight' },
      { kind: 'tomorrow', weather: codedWeather('::CL'), trend: 'warmer', highF: 34 }
    ]);
    expect(render(outlook)).toEqual({
      headline: 'Snow tapering off this afternoon and clearing tonight.',
      detail: 'Snow ends this afternoon. Down to 9° tonight, then sunny and milder tomorrow, near 34°.'
    });
  });

  it('snow moving in', () => {
    const hours: Hour[] = [
      { temp: 37, code: '::BK', pop: 10 }, { temp: 37, code: '::OV', pop: 30 }, // 15, 16
      { temp: 36, code: 'C:L:S', pop: 40 }, { temp: 35, code: 'L:L:S', pop: 60, snow: 0.5 }, // 17, 18
      { temp: 34, code: 'L:L:S', pop: 70, snow: 0.75 }, { temp: 34, code: 'D:L:S', pop: 80, snow: 0.5 }, // 19, 20
      { temp: 33, code: 'C:L:S', pop: 40, snow: 0.25 }, { temp: 33, code: '::OV', pop: 20 } // 21, 22
    ];
    const outlook = build({
      hourly: hourly(local(20, 15), hours),
      daily: [day(local(20, 6), 44, 33, 'D:L:S', 10, 30), day(local(21, 6), 30, 17, 'D:L:S', 10, 81)],
      current: { temperatureF: 38, windGustMph: 12 },
      pressure: { changeHPa: -2 },
      now: local(20, 14)
    });

    expect(outlook?.headline).toEqual([
      { kind: 'precipitationMovingIn', precipitation: 'snow', time: 'thisEvening' },
      { kind: 'turningColder' }
    ]);
    expect(outlook?.detail[0]).toEqual({
      kind: 'precipitationStarts',
      precipitation: 'snow',
      time: 'thisEvening',
      chance: 60,
      amountIn: 2.0
    });
    expect(render(outlook)).toEqual({
      headline: 'Snow moving in this evening and turning colder.',
      detail: 'Snow starts this evening, about 2″. Down to 33° tonight, then snowy and colder tomorrow, near 30°.'
    });
  });

  it('rain likely beyond six hours is not a headline', () => {
    const now = local(17, 8);
    const hours: Hour[] = [...Array.from({ length: 6 }, () => ({ temp: 50, code: '::SC' })), // 09–14
      { temp: 50, code: '::R', pop: 70, rain: 0.2 }]; // 15: 7 hr out
    const outlook = build({
      hourly: hourly(local(17, 9), hours),
      current: { temperatureF: 50, windGustMph: 5 },
      now
    });
    expect(outlook?.headline).toEqual([{ kind: 'littleChange' }]);

    const soon = build({
      hourly: hourly(local(17, 9), hours.slice(2)),
      current: { temperatureF: 50, windGustMph: 5 },
      now
    });
    expect(soon?.headline).toEqual([{ kind: 'precipitationMovingIn', precipitation: 'rain', time: 'thisAfternoon' }]);
    expect(soon && renderHeadline(soon)).toBe('Rain likely this afternoon.');
    expect(soon?.detail[0] && factText(soon.detail[0])).toBe('Rain starts this afternoon, about 0.2″');
  });

  it('warming tomorrow', () => {
    const temps = [40, 39, 37, 36, 35, 34, 34, 33, 33, 33, 33, 34];
    const outlook = build({
      hourly: hourly(local(17, 16), temps.map((temp) => ({ temp, code: '::FW' }))),
      daily: [day(local(17, 6), 42, 30, '::FW'), day(local(18, 6), 52, 31, '::CL')],
      current: { temperatureF: 40, windGustMph: 6 },
      now: local(17, 15)
    });
    expect(outlook?.headline).toEqual([{ kind: 'warmerTomorrow' }]);
    expect(render(outlook)).toEqual({
      headline: 'Warmer tomorrow.',
      detail: 'Down to 33° tonight, then sunny and milder tomorrow, near 52°.'
    });
  });

  it('warming up within twelve hours', () => {
    const temps = [22, 25, 29, 33, 36, 38, 39, 38]; // 08–15
    const outlook = build({
      hourly: hourly(local(18, 8), temps.map((temp) => ({ temp, code: '::CL' }))),
      current: { temperatureF: 21, windGustMph: 3 },
      now: local(18, 7)
    });
    expect(outlook?.headline).toEqual([{ kind: 'warmingUp' }]);
    expect(outlook && renderDetail(outlook)).toBe('Up to 39° this afternoon.');
  });

  it('getting windy', () => {
    const gusts = [6, 8, 10, 14, 18, 22, 26, 32, 28, 20]; // 10–19
    const temps = [36, 37, 38, 39, 40, 40, 39, 38, 37, 36];
    const outlook = build({
      hourly: hourly(local(19, 10), temps.map((temp, i) => ({ temp, code: '::SC', gust: gusts[i] }))),
      daily: [day(local(19, 6), 41, 30, '::SC', 32), day(local(20, 6), 43, 33, '::SC', 26)],
      current: { temperatureF: 35, windGustMph: 5 },
      now: local(19, 9)
    });
    expect(outlook?.headline).toEqual([{ kind: 'gettingWindy', time: 'thisAfternoon', gustMph: 32 }]);
    expect(render(outlook)).toEqual({
      headline: 'Getting windy this afternoon.',
      detail: 'Gusts to 32 mph this afternoon. Up to 40° this afternoon, then partly cloudy tomorrow, near 43°.'
    });
  });

  it('windy by absolute gust, or by tomorrow’s daily gust', () => {
    // Already gusty now, so +15 doesn't trigger, but ≥ 30 mph does.
    const gusty = build({
      hourly: hourly(local(19, 10), [{ temp: 40, code: '::SC', gust: 31 }]),
      current: { temperatureF: 40, windGustMph: 25 },
      now: local(19, 9, 30)
    });
    expect(gusty?.headline).toEqual([{ kind: 'gettingWindy', time: 'thisMorning', gustMph: 31 }]);

    const notWindy = build({
      hourly: hourly(local(19, 10), [{ temp: 40, code: '::SC', gust: 29 }]),
      current: { temperatureF: 40, windGustMph: 25 },
      now: local(19, 9, 30)
    });
    expect(notWindy?.headline).toEqual([{ kind: 'littleChange' }]);

    const tomorrow = build({
      daily: [day(local(20, 6), 40, 30, '::SC', 35)],
      current: { temperatureF: 40, windGustMph: 5 },
      now: local(19, 9, 30)
    });
    expect(tomorrow?.headline).toEqual([{ kind: 'gettingWindy', time: 'tomorrow', gustMph: 35 }]);
    expect(tomorrow && renderDetail(tomorrow)).toBe('Gusts to 35 mph tomorrow. Partly cloudy tomorrow, near 40°.');
  });

  it('little change, from the real payload', () => {
    // suncrestweather.com's hourly and daily forecast on 2026-12-17, as fetched (temperature, gust, code).
    const real: [number, number, string][] = [
      [31, 3, '::SC'], [32, 3, '::SC'], [33, 3, '::SC'], [34, 4, '::FW'], [33, 4, '::FW'], [31, 4, '::FW'],
      [29, 4, '::FW'], [26, 4, '::FW'], [25, 4, '::FW'], [24, 4, '::SC'], [24, 4, '::SC'], [24, 4, '::SC'],
      [24, 3, '::FW'], [24, 3, '::FW'], [24, 3, '::FW'], [24, 4, '::FW'], [23, 4, '::FW'], [23, 4, '::FW'],
      [22, 6, '::FW'], [23, 6, '::FW'], [23, 6, '::FW'], [23, 6, '::FW'], [25, 6, '::FW'], [28, 6, '::FW']
    ];
    const start = 1_797_530_400_000; // 2026-12-17T18:00:00Z
    const hours = real.map(([temp, gust, code], i) =>
      outlookPeriod({
        time: new Date(start + i * 3600_000),
        temperatureF: temp,
        highF: temp,
        lowF: temp,
        windGustMph: gust,
        weatherCode: code
      })
    );
    const daily = [
      day(new Date(1_797_512_400_000), 34, 22, '::FW', 9), // 12-17T13:00Z
      day(new Date(1_797_598_800_000), 35, 23, '::SC', 9), // 12-18T13:00Z
      day(new Date(1_797_685_200_000), 43, 31, '::SC', 19)
    ];
    const outlook = build({
      hourly: hours,
      daily,
      current: { temperatureF: 31, windGustMph: 4 },
      pressure: { changeHPa: 0.3 },
      now: new Date(1_797_529_500_000) // 10:45 MST
    });
    expect(outlook?.headline).toEqual([{ kind: 'littleChange' }]);
    expect(render(outlook)).toEqual({
      headline: 'Little change through tomorrow.',
      detail: 'Down to 24° this evening, then partly cloudy tomorrow, near 35°.'
    });
  });
});

describe('outlook builder: fallbacks', () => {
  it('falls back to the pressure without a forecast', () => {
    const outlook = build({
      current: { temperatureF: 30, windGustMph: 5 },
      pressure: { changeHPa: -4.2 },
      now: local(17, 12)
    });
    expect(outlook).toEqual({
      headline: [{ kind: 'pressure', tendency: 'fallingQuickly' }],
      detail: [{ kind: 'pressureOutlook', tendency: 'fallingQuickly' }]
    });
    expect(render(outlook)).toEqual({ headline: 'Pressure falling quickly.', detail: 'Unsettled weather likely.' });
  });

  it.each([
    [-4.2, 'Pressure falling quickly.', 'Unsettled weather likely.'],
    [-2, 'Pressure falling.', 'Weather may turn unsettled.'],
    [0.2, 'Pressure steady.', 'Little change likely.'],
    [2, 'Pressure rising.', 'Settled weather likely.'],
    [5, 'Pressure rising quickly.', 'Improving weather likely.']
  ])('pressure fallback wording for %s hPa', (hPa, headline, detail) => {
    const outlook = build({ pressure: { changeHPa: hPa }, now: local(17, 12) });
    expect(render(outlook)).toEqual({ headline, detail });
  });

  it('hides the card with no forecast and no pressure', () => {
    expect(build({ current: { temperatureF: 30, windGustMph: 5 }, now: local(17, 12) })).toBeUndefined();
    // A stale forecast, entirely in the past, counts as none.
    const stale = hourly(local(16, 6), [{ temp: 30, code: '::SC' }, { temp: 31, code: '::SC' }]);
    expect(build({ hourly: stale, daily: [day(local(15, 6), 30, 20, '::SC')], now: local(17, 12) })).toBeUndefined();
  });
});

describe('outlook builder: time words around midnight', () => {
  it('reads times in the station time zone', () => {
    // 23:30 local; snow at 00:00 and 01:00 is overnight, not "tomorrow".
    const lateNight = local(17, 23, 30);
    const hours: Hour[] = [{ temp: 30, code: 'L:L:S', pop: 70, snow: 0.3 }, { temp: 29, code: 'L:L:S', pop: 70, snow: 0.3 }];
    const input: OutlookInput = {
      hourly: hourly(local(18, 0), hours),
      current: { temperatureF: 31, windGustMph: 5 },
      now: lateNight
    };
    const outlook = build(input);
    expect(outlook?.headline[0]).toEqual({ kind: 'precipitationMovingIn', precipitation: 'snow', time: 'overnight' });
    expect(outlook && renderHeadline(outlook)).toBe('Snow moving in overnight.');

    // The same instant read in UTC (06:30 on the 18th) is "this morning".
    const utc = build(input, 'UTC');
    expect(utc?.headline[0]).toEqual({ kind: 'precipitationMovingIn', precipitation: 'snow', time: 'thisMorning' });
  });

  const table: [Date, Date, TimeWord][] = [
    // Daytime.
    [local(17, 9), local(17, 10), 'thisMorning'],
    [local(17, 9), new Date(local(17, 4, 59).getTime() + 86_400_000), 'overnight'],
    [local(17, 9), local(17, 12), 'thisAfternoon'],
    [local(17, 9), local(17, 16, 59), 'thisAfternoon'],
    [local(17, 9), local(17, 17), 'thisEvening'],
    [local(17, 9), local(17, 21), 'tonight'],
    [local(17, 9), local(18, 2), 'overnight'],
    [local(17, 9), local(18, 5), 'tomorrow'],
    [local(17, 9), local(18, 20), 'tomorrow'],
    [local(17, 9), local(18, 22), 'tomorrowNight'],
    [local(17, 9), local(19, 3), 'tomorrowNight'],
    [local(17, 9), local(19, 12), { weekday: 7, night: false }], // Saturday
    [local(17, 9), local(19, 23), { weekday: 7, night: true }],
    // Just before midnight.
    [local(17, 23, 30), local(17, 23, 45), 'tonight'],
    [local(17, 23, 30), local(18, 0, 30), 'overnight'],
    [local(17, 23, 30), local(18, 6), 'tomorrow'],
    [local(17, 23, 30), local(18, 21), 'tomorrowNight'],
    // Just after midnight: still last night until 5.
    [local(18, 0, 30), local(18, 2), 'overnight'],
    [local(18, 0, 30), local(18, 9), 'thisMorning'],
    [local(18, 0, 30), local(18, 21, 30), 'tonight'],
    [local(18, 0, 30), local(19, 1), 'tonight'],
    [local(18, 0, 30), local(19, 6), 'tomorrow'],
    [local(18, 0, 30), local(19, 22), 'tomorrowNight']
  ];
  it.each(table)('now %s, target %s', (now, target, expected) => {
    expect(timeWord(target, now, DENVER)).toEqual(expected);
  });
});

describe('outlook builder: headline rules', () => {
  it('takes the top two and skips contradictions', () => {
    const windy: OutlookPhrase = { kind: 'gettingWindy', time: 'tonight', gustMph: 30 };
    expect(headlineFrom([{ kind: 'turningColder' }, { kind: 'warmerTomorrow' }, windy])).toEqual([
      { kind: 'turningColder' },
      windy
    ]);
    expect(headlineFrom([{ kind: 'clearing', time: 'tonight' }, { kind: 'turningColder' }, { kind: 'warmingUp' }])).toEqual([
      { kind: 'clearing', time: 'tonight' },
      { kind: 'turningColder' }
    ]);
    expect(headlineFrom([{ kind: 'warmingUp' }])).toEqual([{ kind: 'warmingUp' }]);
  });

  it('takes precipitation now from the forecast period covering now', () => {
    // No precipitation sensor reading, but the current hour is likely rain and the next three are dry.
    const hours: Hour[] = [
      { temp: 55, code: '::R', pop: 80 }, { temp: 55, code: '::BK', pop: 20 },
      { temp: 56, code: '::SC', pop: 10 }, { temp: 57, code: '::SC', pop: 0 }
    ];
    const outlook = build({
      hourly: hourly(local(17, 13), hours),
      current: { temperatureF: 55, windGustMph: 5 },
      now: local(17, 13, 20)
    });
    expect(outlook?.headline[0]).toEqual({ kind: 'precipitationTaperingOff', precipitation: 'rain', time: 'thisAfternoon' });
    expect(outlook && renderHeadline(outlook)).toBe('Rain tapering off this afternoon.');
  });

  it('types the rain gauge’s catch from the forecast', () => {
    // The gauge is catching something the forecast calls unlikely snow: it is snow, not rain.
    const hours: Hour[] = [
      { temp: 30, code: 'C:L:S', pop: 40 }, { temp: 30, code: '::OV', pop: 20 },
      { temp: 29, code: '::OV', pop: 10 }, { temp: 29, code: '::OV', pop: 0 }
    ];
    const outlook = build({
      hourly: hourly(local(17, 13), hours),
      current: { temperatureF: 30, windGustMph: 5, rainRateInPerHour: 0.02 },
      now: local(17, 13, 20)
    });
    expect(outlook?.headline[0]).toEqual({ kind: 'precipitationTaperingOff', precipitation: 'snow', time: 'thisAfternoon' });
  });

  it('has snow moving in when nothing is falling now', () => {
    const hours: Hour[] = [
      { temp: 30, code: '::OV', pop: 10 }, { temp: 30, code: '::OV', pop: 20 },
      { temp: 29, code: '::OV', pop: 20 }, { temp: 28, code: ':L:S', pop: 70, snow: 0.3 }
    ];
    const outlook = build({
      hourly: hourly(local(17, 13), hours),
      current: { temperatureF: 30, windGustMph: 5 },
      now: local(17, 13, 20)
    });
    expect(outlook?.headline[0]).toEqual({ kind: 'precipitationMovingIn', precipitation: 'snow', time: 'thisAfternoon' });
  });

  it('gives continuing precipitation its end time but no tapering headline', () => {
    const hours: Hour[] = [
      { temp: 28, code: 'D:L:S', pop: 90, snow: 0.5 }, { temp: 28, code: 'D:L:S', pop: 80, snow: 0.5 },
      { temp: 27, code: 'L:L:S', pop: 60, snow: 0.3 }, { temp: 27, code: 'C:L:S', pop: 40, snow: 0.1 },
      { temp: 26, code: '::BK', pop: 20 }
    ];
    const outlook = build({
      hourly: hourly(local(17, 14), [{ temp: 29, code: 'D:L:S', pop: 90, snow: 0.5 }, ...hours]),
      current: { temperatureF: 29, windGustMph: 8 },
      now: local(17, 14, 10)
    });
    expect(outlook?.headline).toEqual([{ kind: 'littleChange' }]);
    expect(outlook?.detail[0]).toEqual({ kind: 'precipitationEnds', precipitation: 'snow', time: 'thisEvening' });
  });
});
