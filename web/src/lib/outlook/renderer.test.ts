import { describe, expect, it } from 'vitest';
import { Unit } from '../../gen/data_v2_values_pb';
import { codedWeather } from './codedWeather';
import { factText, phraseText, renderDetail, renderHeadline, timeWordText } from './renderer';
import type { Outlook, OutlookFact, OutlookPhrase, TimeWord } from './types';
import {
  formatPressure,
  formatRain,
  formatSnow,
  formatSpeed,
  formatTemperature,
  METRIC_UNITS,
  US_UNITS
} from './units';

const mockup: Outlook = {
  headline: [
    { kind: 'precipitationTaperingOff', precipitation: 'snow', time: 'thisAfternoon' },
    { kind: 'clearing', time: 'tonight' }
  ],
  detail: [
    { kind: 'precipitationEnds', precipitation: 'snow', time: 'thisAfternoon' },
    { kind: 'low', f: 9, time: 'tonight' },
    { kind: 'tomorrow', weather: codedWeather('::CL'), trend: 'warmer', highF: 34 }
  ]
};

describe('outlook renderer', () => {
  it('writes the mockup in US units', () => {
    expect(renderHeadline(mockup)).toBe('Snow tapering off this afternoon and clearing tonight.');
    expect(renderDetail(mockup)).toBe(
      'Snow ends this afternoon. Down to 9° tonight, then sunny and milder tomorrow, near 34°.'
    );
  });

  it('writes the same facts in metric units', () => {
    const m = METRIC_UNITS;
    expect(renderDetail(mockup, m)).toBe(
      'Snow ends this afternoon. Down to -13° tonight, then sunny and milder tomorrow, near 1°.'
    );
    expect(factText({ kind: 'gusts', mph: 24, time: 'thisEvening' }, m)).toBe('Gusts to 39 km/h this evening');
    expect(
      factText({ kind: 'precipitationStarts', precipitation: 'snow', time: 'tonight', chance: 70, amountIn: 2 }, m)
    ).toBe('Snow starts tonight, about 5.1 cm');
    expect(
      factText({ kind: 'precipitationStarts', precipitation: 'rain', time: 'tonight', chance: 70, amountIn: 0.5 }, m)
    ).toBe('Rain starts tonight, about 12.7 mm');
  });

  const phrases: [OutlookPhrase, string][] = [
    [{ kind: 'precipitationMovingIn', precipitation: 'snow', time: 'thisEvening' }, 'Snow moving in this evening'],
    [{ kind: 'precipitationMovingIn', precipitation: 'rain', time: 'overnight' }, 'Rain likely overnight'],
    [{ kind: 'precipitationMovingIn', precipitation: 'mixed', time: 'tomorrow' }, 'Rain and snow likely tomorrow'],
    [{ kind: 'precipitationTaperingOff', precipitation: 'snow', time: 'thisMorning' }, 'Snow tapering off this morning'],
    [{ kind: 'precipitationTaperingOff', precipitation: 'mixed', time: 'tonight' }, 'Rain and snow tapering off tonight'],
    [{ kind: 'clearing', time: 'tomorrowNight' }, 'Clearing tomorrow night'],
    [{ kind: 'turningColder' }, 'Turning colder'],
    [{ kind: 'warmingUp' }, 'Warming up'],
    [{ kind: 'warmerTomorrow' }, 'Warmer tomorrow'],
    [{ kind: 'gettingWindy', time: { weekday: 7, night: false }, gustMph: 40 }, 'Getting windy on Saturday'],
    [{ kind: 'littleChange' }, 'Little change through tomorrow'],
    [{ kind: 'pressure', tendency: 'rising' }, 'Pressure rising']
  ];
  it.each(phrases)('phrase %j', (phrase, text) => {
    expect(phraseText(phrase)).toBe(text);
  });

  const facts: [OutlookFact, string][] = [
    [{ kind: 'precipitationStarts', precipitation: 'snow', time: 'thisEvening', chance: 60 }, 'Snow starts this evening, 60% chance'],
    [{ kind: 'precipitationStarts', precipitation: 'mixed', time: 'overnight', chance: 55 }, 'Rain and snow start overnight, 55% chance'],
    [{ kind: 'precipitationStarts', precipitation: 'snow', time: 'tonight', chance: 80, amountIn: 1.5 }, 'Snow starts tonight, about 1.5″'],
    [{ kind: 'precipitationEnds', precipitation: 'rain', time: 'thisAfternoon' }, 'Rain ends this afternoon'],
    [{ kind: 'precipitationEnds', precipitation: 'mixed', time: 'tonight' }, 'Rain and snow end tonight'],
    [{ kind: 'gusts', mph: 35, time: 'tomorrow' }, 'Gusts to 35 mph tomorrow'],
    [{ kind: 'high', f: 45.4, time: 'thisAfternoon' }, 'Up to 45° this afternoon'],
    [{ kind: 'low', f: -3.6, time: 'overnight' }, 'Down to -4° overnight'],
    [{ kind: 'tomorrow', weather: codedWeather('::OV'), trend: 'colder', highF: 28 }, 'cloudy and colder tomorrow, near 28°'],
    [{ kind: 'tomorrow', weather: codedWeather('::FW'), trend: 'warmer', highF: 75 }, 'mostly sunny and warmer tomorrow, near 75°'],
    [{ kind: 'tomorrow', weather: codedWeather('::BK'), trend: 'colder', highF: 68 }, 'mostly cloudy and cooler tomorrow, near 68°'],
    [{ kind: 'tomorrow', weather: codedWeather('::RW'), highF: 55 }, 'rainy tomorrow, near 55°'],
    [{ kind: 'tomorrow', weather: codedWeather('::WM'), highF: 31 }, 'wintry tomorrow, near 31°'],
    [{ kind: 'tomorrow', weather: codedWeather(''), trend: 'warmer', highF: 40 }, 'milder tomorrow, near 40°'],
    [{ kind: 'tomorrow', weather: codedWeather(''), highF: 40 }, 'High near 40° tomorrow']
  ];
  it.each(facts)('fact %j', (fact, text) => {
    expect(factText(fact)).toBe(text);
  });

  it('joins tomorrow only after a temperature', () => {
    const tomorrow: OutlookFact = { kind: 'tomorrow', weather: codedWeather('::SC'), highF: 40 };
    const little: OutlookPhrase[] = [{ kind: 'littleChange' }];
    expect(renderDetail({ headline: little, detail: [{ kind: 'gusts', mph: 30, time: 'tonight' }, tomorrow] })).toBe(
      'Gusts to 30 mph tonight. Partly cloudy tomorrow, near 40°.'
    );
    expect(renderDetail({ headline: little, detail: [{ kind: 'high', f: 38, time: 'thisAfternoon' }, tomorrow] })).toBe(
      'Up to 38° this afternoon, then partly cloudy tomorrow, near 40°.'
    );
    expect(renderDetail({ headline: little, detail: [] })).toBe('');
  });

  const words: [TimeWord, string][] = [
    ['thisMorning', 'this morning'],
    ['thisAfternoon', 'this afternoon'],
    ['thisEvening', 'this evening'],
    ['tonight', 'tonight'],
    ['overnight', 'overnight'],
    ['tomorrow', 'tomorrow'],
    ['tomorrowNight', 'tomorrow night'],
    [{ weekday: 1, night: false }, 'on Sunday'],
    [{ weekday: 6, night: true }, 'Friday night']
  ];
  it.each(words)('time word %j', (word, text) => {
    expect(timeWordText(word)).toBe(text);
  });

  it('formats display units', () => {
    expect(formatTemperature(31.6, US_UNITS)).toBe('32°');
    expect(formatTemperature(-0.4, US_UNITS)).toBe('0°');
    expect(formatTemperature(32, METRIC_UNITS)).toBe('0°');
    expect(formatSpeed(23.6, US_UNITS)).toBe('24 mph');
    expect(formatSpeed(24, METRIC_UNITS)).toBe('39 km/h');
    expect(formatSpeed(23, { ...US_UNITS, speed: Unit.KN })).toBe('20 kn');
    expect(formatPressure(4.06 / 33.8639, US_UNITS)).toBe('0.12 inHg'); // 4.06 hPa
    expect(formatPressure(-0.12, METRIC_UNITS)).toBe('-4.1 hPa');
    expect(formatRain(1.84, US_UNITS)).toBe('1.84″');
    expect(formatRain(1.8, US_UNITS)).toBe('1.8″');
    expect(formatSnow(46.34, US_UNITS)).toBe('46.3″');
    expect(formatSnow(2, US_UNITS)).toBe('2″');
    expect(formatSnow(2, METRIC_UNITS)).toBe('5.1 cm');
    expect(formatRain(1, METRIC_UNITS)).toBe('25.4 mm');
  });
});
