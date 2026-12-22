import { describe, expect, it } from 'vitest';
import { approximateAmount, spokenAmount, writtenAmount } from './amount';
import { buildOutlook } from './builder';
import { codedWeather } from './codedWeather';
import { dayNote } from './forecastOutlook';
import {
  clockHourText,
  dayNoteText,
  factText,
  phraseText,
  renderDetail,
  renderHeadline
} from './renderer';
import {
  addHours,
  dayRow,
  DENVER,
  hour,
  local,
  mockupDays,
  NOW,
  realDays,
  realHours
} from './testFixtures';
import type { AmountKind, Outlook, OutlookConditions, OutlookPeriod } from './types';
import { METRIC_UNITS, US_UNITS, type DisplayUnits } from './units';

const tenDay = (days: OutlookPeriod[], now = NOW) => buildOutlook({ daily: days, now, horizon: 'tenDay' }, DENVER);

const next24 = (hours: OutlookPeriod[], current?: OutlookConditions, now = NOW) =>
  buildOutlook({ hourly: hours, current, now, horizon: 'next24Hours' }, DENVER);

function text(outlook: Outlook | undefined, units: DisplayUnits = US_UNITS): string[] {
  return outlook ? [renderHeadline(outlook), renderDetail(outlook, units)] : [];
}

type Day = [high: number | undefined, low: number | undefined, pop: number, snow: number, rain: number, code: string];

const days = (values: Day[]) =>
  values.map(([high, low, pop, snow, rain, code], i) =>
    dayRow({ time: local(17 + i, 12), highF: high, lowF: low, pop, precipitationIn: rain, snowIn: snow, weatherCode: code })
  );

describe('ten days', () => {
  it('the mockup snow week', () => {
    expect(text(tenDay(mockupDays()))).toEqual([
      'Mild through Sunday, then snow and much colder.',
      'Highs 34° to 44° through Sunday. About 3–4″ of snow Monday into Tuesday. A sharp cold snap: highs falling from 44° Sunday to 19° Tuesday, lows near 11° Wednesday.'
    ]);
  });

  it('the real payload', () => {
    const outlook = tenDay(realDays());
    expect(outlook?.headline).toEqual([
      {
        kind: 'spell',
        spell: { kind: { dry: true, character: 'mild' }, through: { weekday: 1, nextWeek: false }, dayCount: 4, coversForecast: false }
      },
      { kind: 'change', precipitation: 'snow', drying: false, temperature: { trend: 'colder', isLarge: true, highF: 18 } }
    ]);
    expect(text(outlook)).toEqual([
      'Mild through Sunday, then snow and much colder.',
      'Highs 34° to 44° through Sunday. About 4–5″ of snow Monday into Tuesday. A sharp cold snap: highs falling from 44° Sunday to 18° Tuesday, lows near 12° Tuesday.'
    ]);
    expect(text(outlook, METRIC_UNITS)).toEqual([
      'Mild through Sunday, then snow and much colder.',
      'Highs 1° to 7° through Sunday. About 11–12 cm of snow Monday into Tuesday. A sharp cold snap: highs falling from 7° Sunday to -8° Tuesday, lows near -11° Tuesday.'
    ]);
  });

  const dry = (high: number | undefined, low: number | undefined): Day => [high, low, 0, 0, 0, '::SC'];
  const wet = (high: number, low: number, code: string, { pop = 80, snow = 0, rain = 0 } = {}): Day => [
    high,
    low,
    pop,
    snow,
    rain,
    code
  ];
  const cases: [string, Day[], string[]][] = [
    [
      'steady all ten days',
      [dry(70, 50), dry(72, 52), dry(71, 51), dry(73, 50), dry(74, 53), dry(72, 49), dry(70, 48), dry(71, 50), dry(73, 51), dry(74, 52)],
      ['Warm for the next 10 days.', 'Highs 70° to 74° through next Saturday. Lows near 48° Wednesday.']
    ],
    [
      'rain first, then drier and warmer',
      [wet(55, 40, ':L:R', { rain: 0.4 }), wet(54, 42, '::R', { rain: 0.3 }), dry(66, 45), dry(68, 47)],
      ['Rain through tomorrow, then drier and warmer.', 'About 0.7″ of rain today into tomorrow, then highs near 68° Sunday.']
    ],
    [
      'warming without precipitation',
      [dry(20, 5), dry(22, 8), dry(35, 20), dry(40, 25)],
      ['Cold through tomorrow, then much milder.', 'Highs 20° to 22° through tomorrow. A break from the cold: highs climbing from 20° today to 40° Sunday.']
    ],
    [
      'change tomorrow',
      [dry(78, 60), wet(70, 55, '::T', { pop: 60, rain: 0.05 })],
      ['Warm today, then rain and cooler.', 'High near 78° today. Rain likely tomorrow, then lows near 55° tomorrow.']
    ],
    [
      'mixed precipitation',
      [dry(38, 28), wet(34, 25, ':L:RS', { snow: 1.2, rain: 0.3 }), dry(36, 22)],
      ['Mild today, then a wintry mix.', 'High near 38° today. About 1″ of snow and about 0.3″ of total precipitation tomorrow.']
    ],
    ['one day only', [dry(45, 30)], ['Mild today.', 'High near 45° today. Lows near 30° today.']],
    [
      'snow and a sharp cold snap, then milder',
      [
        wet(46, 26, ':L:S', { pop: 94, snow: 1.5 }),
        wet(25, 19, ':L:S', { pop: 65, snow: 0.6 }),
        wet(20, 13, ':L:S', { pop: 65, snow: 1.3 }),
        dry(25, 12),
        dry(31, 26),
        dry(37, 24),
        dry(37, 29)
      ],
      [
        'Snow and much colder through Saturday, then drier and milder.',
        'About 3–4″ of snow today into Saturday. A sharp cold snap: highs falling from 46° today to 20° Saturday, lows near 12° Sunday, then highs near 37° Tuesday.'
      ]
    ],
    [
      'a break from the heat',
      [dry(98, 70), dry(97, 70), dry(90, 66), dry(85, 62), dry(80, 60), dry(78, 58)],
      ['Hot for the next 6 days.', 'A break from the heat: highs falling from 98° today to 78° Tuesday, lows near 58° Tuesday.']
    ],
    [
      'heat building gradually',
      [dry(72, 55), dry(76, 58), dry(81, 60), dry(86, 62), dry(90, 65), dry(91, 66)],
      ['Hot for the next 6 days.', 'Heat building: highs climbing from 72° today to 91° Tuesday.']
    ],
    [
      'lows climbing out of the cold',
      [dry(25, 10), dry(28, 14), dry(30, 22), dry(32, 29), dry(31, 27)],
      ['Cold for the next 5 days.', 'Highs 25° to 32° through Monday. A break from the cold: lows climbing from 10° today to 29° Sunday.']
    ],
    [
      'highs falling out of the heat',
      [dry(95, 70), dry(90, 68), dry(84, 64), dry(78, 62)],
      ['Hot for the next 4 days.', 'A break from the heat: highs falling from 95° today to 78° Sunday, lows near 62° Sunday.']
    ],
    [
      'hot nights easing',
      [dry(95, 75), dry(92, 72), dry(88, 64), dry(84, 58)],
      ['Hot for the next 4 days.', 'Highs 84° to 95° through Sunday. A break from the heat: lows falling from 75° today to 58° Sunday.']
    ],
    [
      'relief from the cold after rain',
      [wet(10, -2, '::R', { rain: 0.2 }), dry(18, 5), dry(30, 15), dry(34, 20)],
      ['Rain today, then drier and much milder.', 'About 0.2″ of rain today. A break from the cold: highs climbing from 10° today to 34° Sunday.']
    ],
    ['no highs', [dry(undefined, 30), dry(undefined, 28)], ['Dry for the next 2 days.', 'Lows near 28° tomorrow.']]
  ];
  it.each(cases)('%s', (_name, values, expected) => {
    expect(text(tenDay(days(values)))).toEqual(expected);
  });

  it('needs a day from today', () => {
    expect(tenDay([])).toBeUndefined();
    expect(tenDay(realDays(), local(28, 9))).toBeUndefined();
  });
});

describe('next 24 hours', () => {
  it('the real payload', () => {
    expect(text(next24(realHours()))).toEqual([
      'Partly cloudy and near freezing this afternoon.',
      'Down to 25° around 5 AM, feeling like 18° around 5 AM. Light wind, no precipitation.'
    ]);
    expect(text(next24(realHours()), METRIC_UNITS)[1]).toBe(
      'Down to -4° around 5 AM, feeling like -8° around 5 AM. Light wind, no precipitation.'
    );
  });

  it('from the morning', () => {
    // From 9 AM the next day the rest of the payload warms up all day.
    expect(text(next24(realHours(), undefined, local(18, 9)))).toEqual([
      'Mostly sunny and near freezing this morning.',
      'Up to 37° around 2 PM, feeling like 21° around 9 AM. Light wind, no precipitation.'
    ]);
  });

  describe('cases', () => {
    const start = local(17, 15);
    const at = (i: number) => addHours(start, i);
    const hours = (make: (i: number) => OutlookPeriod) => Array.from({ length: 24 }, (_, i) => make(i));

    it('snow moving in', () => {
      const snowMovingIn = hours((i) =>
        i < 4
          ? hour(at(i), 30, { feelsLike: 24, code: '::OV' })
          : hour(at(i), 26, { feelsLike: 20, pop: 80, snow: 0.3, code: ':L:S' })
      );
      expect(text(next24(snowMovingIn))).toEqual([
        'Snow moving in this evening.',
        'Snow starts this evening, about 6″. Down to 26° around 7 PM, feeling like 20° around 7 PM. Light wind.'
      ]);
    });

    it('snow tapering', () => {
      const tapering = hours((i) =>
        hour(at(i), 28 + i / 4, {
          pop: i === 0 ? 80 : 10,
          snow: i === 0 ? 0.2 : 0,
          code: i === 0 ? ':L:S' : '::BK'
        })
      );
      expect(text(next24(tapering, { temperatureF: 28, windGustMph: 5 }))).toEqual([
        'Snow tapering off this afternoon.',
        'Snow ends this afternoon. Up to 34° around 2 PM. Light wind.'
      ]);
    });

    it('windy and warm', () => {
      const windyWarm = hours((i) =>
        hour(at(i), 70 + (i % 12), { feelsLike: 70 + (i % 12), wind: 18, gust: i === 2 ? 38 : 25, code: '::CL' })
      );
      expect(text(next24(windyWarm))).toEqual([
        'Sunny and warm this afternoon and getting windy this evening.',
        'Up to 81° around 2 AM. Windy, gusts to 38 mph, no precipitation.'
      ]);
    });

    it('clearing at night', () => {
      const clearingNight = hours((i) =>
        hour(at(i + 6), 50, { feelsLike: 50, wind: 2, gust: 2, code: i < 3 ? '::OV' : '::CL' })
      );
      expect(text(next24(clearingNight, undefined, at(6)))).toEqual([
        'Cloudy and mild tonight and clearing overnight.',
        'Calm, no precipitation.'
      ]);
    });

    it('gives gusts only from the breezy threshold', () => {
      const steadyBreeze = hours((i) => hour(at(i), 50, { feelsLike: 50, wind: 12, gust: 15, code: '::CL' }));
      expect(text(next24(steadyBreeze))[1]).toBe('Breezy, no precipitation.');
      const gustyBreeze = hours((i) => hour(at(i), 50, { feelsLike: 50, wind: 12, gust: 22, code: '::CL' }));
      expect(text(next24(gustyBreeze))[1]).toBe('Breezy, gusts to 22 mph, no precipitation.');
    });
  });

  it('the headline gives a front', () => {
    const start = local(17, 15);
    const hours = (temperature: (i: number) => number) =>
      Array.from({ length: 24 }, (_, i) => hour(addHours(start, i), temperature(i), { code: '::OV' }));
    // 58° now, 35° a day on: a strong front.
    const front = next24(hours((i) => 58 - i));
    expect(front?.headline[front.headline.length - 1]).toEqual({
      kind: 'change',
      precipitation: 'none',
      drying: false,
      temperature: { trend: 'colder', isLarge: true, highF: 35 }
    });
    expect(text(front)[0]).toBe('Cloudy and mild this afternoon, then much colder.');
    // Warmer a day on, but by less than a large change: no change phrase.
    const milder = next24(hours((i) => 40 + i * 0.6));
    expect(milder?.headline.some((p) => p.kind === 'change') ?? true).toBe(false);
    // A big daily rise and fall that ends where it started is not a front.
    const daily = next24(hours((i) => 30 + 25 * Math.sin((i / 24) * 2 * Math.PI)));
    expect(daily?.headline.length).toBe(1);
  });

  it('needs an hour', () => {
    expect(next24([])).toBeUndefined();
    expect(next24(realHours(), undefined, local(19, 12))).toBeUndefined();
  });
});

describe('day note', () => {
  it('the mockup Monday', () => {
    const mockup = mockupDays();
    const note = dayNote(mockup[4] as OutlookPeriod, mockup[5]);
    expect(note.facts).toEqual([
      { kind: 'precipitation', precipitation: 'snow', amounts: [{ kind: 'snow', inches: 1.96 }] },
      { kind: 'turning', change: { trend: 'colder', isLarge: true, highF: 19 } }
    ]);
    expect(dayNoteText(note)).toBe('About 2″ of snow. Turning much colder at night.');
    expect(dayNoteText(note, METRIC_UNITS)).toBe('About 5 cm of snow. Turning much colder at night.');
  });

  const real = realDays();
  const cases: [string, OutlookPeriod, OutlookPeriod | undefined, string][] = [
    ['real Monday', real[4] as OutlookPeriod, real[5], 'About 3″ of snow. Turning colder at night.'],
    ['chance, then milder', real[6] as OutlookPeriod, real[7], '40% chance of snow. Milder the next day.'],
    ['dry', real[8] as OutlookPeriod, real[9], 'No precipitation expected.'],
    ['last day', real[9] as OutlookPeriod, undefined, 'No precipitation expected.'],
    [
      'likely but too little to give',
      dayRow({ time: NOW, highF: 50, lowF: 40, pop: 60, precipitationIn: 0.03, weatherCode: ':L:R' }),
      undefined,
      'Rain likely.'
    ],
    [
      'freezing rain with ice',
      dayRow({ time: NOW, highF: 33, lowF: 28, pop: 70, precipitationIn: 0.3, iceIn: 0.1, weatherCode: '::ZR' }),
      undefined,
      'About 0.3″ of rain. About 0.1″ of ice.'
    ],
    [
      'windy, warmer',
      dayRow({ time: NOW, highF: 60, lowF: 40, windGustMph: 45, weatherCode: '::CL' }),
      dayRow({ time: NOW, highF: 78, lowF: 50 }),
      'Much warmer the next day. Gusts to 45 mph.'
    ],
    [
      'missing high',
      dayRow({ time: NOW, lowF: 40 }),
      dayRow({ time: NOW, highF: 10, lowF: 0 }),
      'No precipitation expected.'
    ],
    // The last day has nothing to compare with: no change is given.
    [
      'last day, gusty',
      dayRow({ time: NOW, highF: 70, lowF: 50, windGustMph: 40, weatherCode: '::CL' }),
      undefined,
      'Gusts to 40 mph.'
    ]
  ];
  it.each(cases)('%s', (_name, day, next, expected) => {
    expect(dayNoteText(dayNote(day, next))).toBe(expected);
  });
});

describe('amount words', () => {
  const amount = (kind: AmountKind, inches: number, units: DisplayUnits = US_UNITS) => {
    const a = approximateAmount({ kind, inches }, units);
    return [writtenAmount(a), spokenAmount(a)];
  };
  const cases: [string[], string[]][] = [
    [amount('snow', 1.96), ['about 2″', 'about 2 inches']],
    [amount('snow', 3.67), ['about 3–4″', 'about 3 to 4 inches']],
    [amount('snow', 4.2), ['about 4″', 'about 4 inches']],
    [amount('snow', 1.1), ['about 1″', 'about 1 inch']],
    [amount('snow', 0.4), ['less than 1″', 'less than 1 inch']],
    [amount('rain', 0.27), ['about 0.3″', 'about 0.3 inches']],
    [amount('rain', 1.24), ['about 1.2″', 'about 1.2 inches']],
    [amount('rain', 0.05), ['less than 0.1″', 'less than 0.1 inches']],
    [amount('ice', 0.1), ['about 0.1″', 'about 0.1 inches']],
    [amount('snow', 1.96, METRIC_UNITS), ['about 5 cm', 'about 5 centimeters']],
    [amount('snow', 3.67, METRIC_UNITS), ['about 9–10 cm', 'about 9 to 10 centimeters']],
    [amount('rain', 0.27, METRIC_UNITS), ['about 7 mm', 'about 7 millimeters']],
    [amount('rain', 0.02, METRIC_UNITS), ['less than 1 mm', 'less than 1 millimeter']]
  ];
  it.each(cases)('%j', (actual, expected) => {
    expect(actual).toEqual(expected);
  });
});

describe('rendering the forecast phrases and facts', () => {
  it('writes them', () => {
    expect(
      phraseText({
        kind: 'spell',
        spell: { kind: { dry: false, precipitation: 'mixed' }, through: 'tomorrow', dayCount: 2, coversForecast: false }
      })
    ).toBe('Rain and snow through tomorrow');
    expect(
      phraseText({
        kind: 'spell',
        spell: {
          kind: { dry: true, character: 'veryCold' },
          through: { weekday: 7, nextWeek: true },
          dayCount: 9,
          coversForecast: false
        }
      })
    ).toBe('Very cold through next Saturday');
    expect(
      phraseText({
        kind: 'change',
        precipitation: 'none',
        drying: false,
        temperature: { trend: 'colder', isLarge: false, highF: 70 }
      })
    ).toBe('then cooler');
    expect(
      phraseText({ kind: 'conditions', weather: codedWeather('::FW'), night: true, feel: 'belowFreezing', time: 'overnight' })
    ).toBe('mostly clear and below freezing overnight');
    expect(phraseText({ kind: 'conditions', weather: codedWeather('::F'), night: false, time: 'thisMorning' })).toBe(
      'Quiet weather this morning'
    );
    expect(
      factText({
        kind: 'precipitationTotal',
        precipitation: 'snow',
        amounts: [],
        from: { weekday: 2, nextWeek: false },
        to: { weekday: 4, nextWeek: false }
      })
    ).toBe('Snow likely Monday into Wednesday');
    expect(factText({ kind: 'wind', word: 'breezy', gustMph: 24 })).toBe('Breezy, gusts to 24 mph');
    expect(factText({ kind: 'wind', word: 'windy', gustMph: 40 }, METRIC_UNITS)).toBe('Windy, gusts to 64 km/h');
    expect(factText({ kind: 'upTo', f: 34, hour: 14 })).toBe('Up to 34° around 2 PM');
    expect(factText({ kind: 'downTo', f: 9, hour: 0 })).toBe('Down to 9° around midnight');
    expect(clockHourText(12)).toBe('noon');
    expect(clockHourText(9)).toBe('9 AM');
  });
});
