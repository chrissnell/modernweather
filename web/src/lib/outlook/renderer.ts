// Turns an outlook into headline and detail sentences, and a day note into
// its line, writing values in the display units.

import { approximateAmount, writtenAmount } from './amount';
import { CloudCover, type CodedWeather, type Precipitation } from './codedWeather';
import type {
  Amount,
  AmountKind,
  ClockHour,
  ConditionsFeel,
  DayNote,
  DayNoteFact,
  DaySpell,
  DayWord,
  Outlook,
  OutlookFact,
  OutlookPhrase,
  PressureKind,
  TemperatureChange,
  TemperatureCharacter,
  TemperatureSwing,
  TemperatureTrend,
  TimeWord
} from './types';
import { formatRain, formatSnow, formatSpeed, formatTemperature, US_UNITS, type DisplayUnits } from './units';
import { sameDayWord, weekdayName } from './words';

const capitalizingFirst = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);
const lowercasingFirst = (text: string) => text.charAt(0).toLowerCase() + text.slice(1);

/**
 * "Snow tapering off this afternoon and clearing tonight."
 * A ten-day change joins with ", then": "Mild through Sunday, then snow and much colder."
 */
export function renderHeadline(outlook: Outlook): string {
  const [first, ...rest] = outlook.headline;
  if (!first) return '';
  let text = capitalizingFirst(phraseText(first));
  for (const phrase of rest) {
    text += (phrase.kind === 'change' ? ', ' : ' and ') + lowercasingFirst(phraseText(phrase));
  }
  return `${text}.`;
}

/**
 * "Snow ends this afternoon. Down to 9° tonight, then sunny and milder tomorrow, near 34°."
 * Some facts join the sentence before them (see `connector`).
 */
export function renderDetail(outlook: Outlook, units: DisplayUnits = US_UNITS): string {
  const sentences: string[] = [];
  let previous: OutlookFact | undefined;
  for (const fact of outlook.detail) {
    const clause = factText(fact, units);
    const join = previous && connector(previous, fact);
    const last = sentences.length > 0 ? sentences[sentences.length - 1] : undefined;
    if (join && last !== undefined) {
      sentences[sentences.length - 1] = last + join + lowercasingFirst(clause);
    } else {
      sentences.push(capitalizingFirst(clause));
    }
    previous = fact;
  }
  return sentences.map((s) => `${s}.`).join(' ');
}

/** How a fact joins the one before it, or undefined for a new sentence. */
function connector(previous: OutlookFact, fact: OutlookFact): string | undefined {
  const p = previous.kind;
  const f = fact.kind;
  if ((p === 'low' || p === 'high') && f === 'tomorrow') return ', then ';
  if ((p === 'precipitationTotal' || p === 'temperatureSwing') && (f === 'lowsNear' || f === 'highsNear')) {
    return ', then ';
  }
  if ((p === 'upTo' || p === 'downTo') && f === 'feelsLike') return ', ';
  if (p === 'wind' && f === 'noPrecipitation') return ', ';
  return undefined;
}

/** The day detail note: "About 2″ of snow. Turning much colder at night." */
export function dayNoteText(note: DayNote, units: DisplayUnits = US_UNITS): string {
  return note.facts.map((f) => `${capitalizingFirst(dayNoteFactText(f, units))}.`).join(' ');
}

// MARK: Phrases

export function phraseText(phrase: OutlookPhrase): string {
  switch (phrase.kind) {
    case 'precipitationMovingIn': {
      const time = timeWordText(phrase.time);
      if (phrase.precipitation === 'snow') return `Snow moving in ${time}`;
      if (phrase.precipitation === 'rain') return `Rain likely ${time}`;
      return `Rain and snow likely ${time}`;
    }
    case 'precipitationTaperingOff':
      return `${precipitationName(phrase.precipitation)} tapering off ${timeWordText(phrase.time)}`;
    case 'clearing':
      return `Clearing ${timeWordText(phrase.time)}`;
    case 'turningColder':
      return 'Turning colder';
    case 'warmingUp':
      return 'Warming up';
    case 'warmerTomorrow':
      return 'Warmer tomorrow';
    case 'gettingWindy':
      return `Getting windy ${timeWordText(phrase.time)}`;
    case 'littleChange':
      return 'Little change through tomorrow';
    case 'pressure':
      return `Pressure ${pressureWords(phrase.tendency)}`;
    case 'spell':
      return spellText(phrase.spell);
    case 'change': {
      const parts = [
        phrase.precipitation === 'none' ? undefined : changeName(phrase.precipitation),
        phrase.drying ? 'drier' : undefined,
        phrase.temperature && changeWords(phrase.temperature)
      ].filter((p) => p !== undefined);
      return `then ${parts.join(' and ')}`;
    }
    case 'conditions': {
      const words = [sky(phrase.weather, phrase.night), phrase.feel && feelWords(phrase.feel)]
        .filter((w) => w !== undefined)
        .join(' and ');
      return `${words || 'Quiet weather'} ${timeWordText(phrase.time)}`;
    }
  }
}

function spellText(spell: DaySpell): string {
  let word = spell.kind.dry
    ? spell.kind.character
      ? characterName(spell.kind.character)
      : 'Dry'
    : precipitationName(spell.kind.precipitation);
  if (spell.temperature) word += ` and ${changeWords(spell.temperature)}`;
  let when: string;
  if (spell.coversForecast && spell.dayCount > 1) when = `for the next ${spell.dayCount} days`;
  else if (spell.through === 'today') when = 'today';
  else when = `through ${dayWordText(spell.through)}`;
  return `${word} ${when}`;
}

// MARK: Facts

export function factText(fact: OutlookFact, units: DisplayUnits = US_UNITS): string {
  const temp = (f: number) => formatTemperature(f, units);
  switch (fact.kind) {
    case 'precipitationStarts': {
      const verb = fact.precipitation === 'mixed' ? 'start' : 'starts';
      const start = `${precipitationName(fact.precipitation)} ${verb} ${timeWordText(fact.time)}`;
      if (fact.amountIn !== undefined) {
        const formatted =
          fact.precipitation === 'rain' ? formatRain(fact.amountIn, units) : formatSnow(fact.amountIn, units);
        return `${start}, about ${formatted}`;
      }
      return `${start}, ${fact.chance}% chance`;
    }
    case 'precipitationEnds': {
      const verb = fact.precipitation === 'mixed' ? 'end' : 'ends';
      return `${precipitationName(fact.precipitation)} ${verb} ${timeWordText(fact.time)}`;
    }
    case 'gusts':
      return `Gusts to ${formatSpeed(fact.mph, units)} ${timeWordText(fact.time)}`;
    case 'low':
      return `Down to ${temp(fact.f)} ${timeWordText(fact.time)}`;
    case 'high':
      return `Up to ${temp(fact.f)} ${timeWordText(fact.time)}`;
    case 'tomorrow': {
      const words = [sky(fact.weather), fact.trend && trendWord(fact.trend, fact.highF)].filter(
        (w) => w !== undefined
      );
      if (words.length === 0) return `High near ${temp(fact.highF)} tomorrow`;
      return `${words.join(' and ')} tomorrow, near ${temp(fact.highF)}`;
    }
    case 'pressureOutlook':
      return {
        fallingQuickly: 'Unsettled weather likely',
        falling: 'Weather may turn unsettled',
        steady: 'Little change likely',
        rising: 'Settled weather likely',
        risingQuickly: 'Improving weather likely'
      }[fact.tendency];
    case 'highs': {
      const low = temp(fact.lowestF);
      const high = temp(fact.highestF);
      if (fact.through === 'today') return `High near ${high} today`;
      const when = `through ${dayWordText(fact.through)}`;
      return low === high ? `Highs near ${high} ${when}` : `Highs ${low} to ${high} ${when}`;
    }
    case 'precipitationTotal': {
      const span = sameDayWord(fact.from, fact.to)
        ? dayWordText(fact.from)
        : `${dayWordText(fact.from)} into ${dayWordText(fact.to)}`;
      if (fact.amounts.length === 0) return `${precipitationName(fact.precipitation)} likely ${span}`;
      return `${amountsText(fact.amounts, units)} ${span}`;
    }
    case 'lowsNear':
      return `Lows near ${temp(fact.f)} ${dayWordText(fact.day)}`;
    case 'highsNear':
      return `Highs near ${temp(fact.f)} ${dayWordText(fact.day)}`;
    case 'temperatureSwing':
      return swingText(fact.swing, units);
    case 'upTo':
      return `Up to ${temp(fact.f)} around ${clockHourText(fact.hour)}`;
    case 'downTo':
      return `Down to ${temp(fact.f)} around ${clockHourText(fact.hour)}`;
    case 'feelsLike':
      return `Feeling like ${temp(fact.f)} around ${clockHourText(fact.hour)}`;
    case 'wind': {
      const name = { calm: 'Calm', light: 'Light wind', breezy: 'Breezy', windy: 'Windy' }[fact.word];
      return fact.gustMph === undefined ? name : `${name}, gusts to ${formatSpeed(fact.gustMph, units)}`;
    }
    case 'noPrecipitation':
      return 'No precipitation';
  }
}

/** "A sharp cold snap: highs falling from 46° today to 20° Tuesday, lows near 12° Wednesday". */
function swingText(swing: TemperatureSwing, units: DisplayUnits): string {
  const temp = (f: number) => formatTemperature(f, units);
  const verb = swing.trend === 'colder' ? 'falling' : 'climbing';
  const measure = swing.measure === 'highs' ? 'Highs' : 'Lows';
  let text =
    `${measure} ${verb} from ${temp(swing.fromF)} ${dayWordText(swing.fromDay)}` +
    ` to ${temp(swing.toF)} ${dayWordText(swing.toDay)}`;
  if (swing.lowF !== undefined && swing.lowDay !== undefined) {
    text += `, lows near ${temp(swing.lowF)} ${dayWordText(swing.lowDay)}`;
  }
  const lead = swing.feel && {
    coldSnap: 'A sharp cold snap',
    heatBuilding: 'Heat building',
    reliefFromCold: 'A break from the cold',
    reliefFromHeat: 'A break from the heat'
  }[swing.feel];
  return lead ? `${lead}: ${lowercasingFirst(text)}` : text;
}

export function dayNoteFactText(fact: DayNoteFact, units: DisplayUnits = US_UNITS): string {
  switch (fact.kind) {
    case 'precipitation':
      return fact.amounts.length === 0
        ? `${precipitationName(fact.precipitation)} likely`
        : amountsText(fact.amounts, units);
    case 'chance':
      return `${fact.chance}% chance of ${precipitationName(fact.precipitation).toLowerCase()}`;
    case 'ice':
      return amountsText([{ kind: 'ice', inches: fact.inches }], units);
    case 'turning':
      return fact.change.trend === 'colder'
        ? `Turning ${changeWords(fact.change)} at night`
        : `${changeWords(fact.change)} the next day`;
    case 'gusts':
      return `Gusts to ${formatSpeed(fact.mph, units)}`;
    case 'dry':
      return 'No precipitation expected';
  }
}

/** "About 3–4″ of snow and about 0.3″ of rain". */
export function amountsText(amounts: readonly Amount[], units: DisplayUnits = US_UNITS): string {
  return capitalizingFirst(
    amounts
      .map((a) => `${writtenAmount(approximateAmount(a, units))} of ${amountName(a.kind)}`)
      .join(' and ')
  );
}

/** "today", "tomorrow", "Monday", "next Saturday". */
export function dayWordText(day: DayWord): string {
  if (day === 'today' || day === 'tomorrow') return day;
  return (day.nextWeek ? 'next ' : '') + weekdayName(day.weekday);
}

/** "2 PM", "noon", "midnight". */
export function clockHourText(hour: ClockHour): string {
  const h = ((hour % 24) + 24) % 24;
  if (h === 0) return 'midnight';
  if (h === 12) return 'noon';
  return `${h % 12} ${h < 12 ? 'AM' : 'PM'}`;
}

const TIME_WORDS = {
  thisMorning: 'this morning',
  thisAfternoon: 'this afternoon',
  thisEvening: 'this evening',
  tonight: 'tonight',
  overnight: 'overnight',
  tomorrow: 'tomorrow',
  tomorrowNight: 'tomorrow night'
} as const;

export function timeWordText(time: TimeWord): string {
  if (typeof time === 'string') return TIME_WORDS[time];
  return time.night ? `${weekdayName(time.weekday)} night` : `on ${weekdayName(time.weekday)}`;
}

// MARK: Words

function precipitationName(type: Precipitation): string {
  return type === 'snow' ? 'Snow' : type === 'rain' ? 'Rain' : 'Rain and snow';
}

/** Night uses "clear" and "mostly clear" for the sunny words. */
function sky(weather: CodedWeather, night = false): string | undefined {
  switch (weather.precipitation) {
    case 'snow':
      return 'snowy';
    case 'rain':
      return 'rainy';
    case 'mixed':
      return 'wintry';
    case 'none':
      break;
  }
  switch (weather.cloudCover) {
    case CloudCover.clear:
      return night ? 'clear' : 'sunny';
    case CloudCover.few:
      return night ? 'mostly clear' : 'mostly sunny';
    case CloudCover.scattered:
      return 'partly cloudy';
    case CloudCover.broken:
      return 'mostly cloudy';
    case CloudCover.overcast:
      return 'cloudy';
    case undefined:
      return undefined;
  }
}

function amountName(kind: AmountKind): string {
  return { snow: 'snow', rain: 'rain', liquid: 'total precipitation', ice: 'ice' }[kind];
}

/** The precipitation after "then": "snow", "rain", "a wintry mix". */
function changeName(type: Precipitation): string {
  return type === 'snow' ? 'snow' : type === 'rain' ? 'rain' : 'a wintry mix';
}

function characterName(character: TemperatureCharacter): string {
  return { veryCold: 'Very cold', cold: 'Cold', mild: 'Mild', warm: 'Warm', hot: 'Hot' }[character];
}

function feelWords(feel: ConditionsFeel): string {
  if (typeof feel !== 'string') return characterName(feel.character).toLowerCase();
  return { aboveFreezing: 'above freezing', belowFreezing: 'below freezing', nearFreezing: 'near freezing' }[feel];
}

/** "much colder", "milder", "cooler" (warm weather, by the high it changes to). */
function changeWords(change: TemperatureChange): string {
  return (change.isLarge ? 'much ' : '') + trendWord(change.trend, change.highF);
}

/** A high at or above this reads as warm weather: "warmer"/"cooler" instead of "milder"/"colder". */
const WARM_WEATHER_HIGH_F = 60;

function trendWord(trend: TemperatureTrend, highF: number): string {
  const warmWeather = highF >= WARM_WEATHER_HIGH_F;
  if (trend === 'warmer') return warmWeather ? 'warmer' : 'milder';
  return warmWeather ? 'cooler' : 'colder';
}

function pressureWords(kind: PressureKind): string {
  return {
    fallingQuickly: 'falling quickly',
    falling: 'falling',
    steady: 'steady',
    rising: 'rising',
    risingQuickly: 'rising quickly'
  }[kind];
}
