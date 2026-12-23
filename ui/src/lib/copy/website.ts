import { field, type FieldCopy } from './types';

/** The unit presets, in the order the picker lists them. Same codes as the server's. */
export const UNIT_PRESETS = ['us', 'metric', 'uk', 'canada', 'metric_ms'] as const;

/** The units each reading can be shown in, in picker order. Same codes as the server's. */
export const UNIT_CHOICES = {
  temperature: ['degF', 'degC'],
  speed: ['mph', 'km/h', 'm/s', 'kn'],
  pressure: ['inHg', 'hPa', 'kPa', 'mmHg'],
  rain: ['in', 'mm'],
  snow: ['in', 'cm', 'mm'],
  distance: ['mi', 'km']
} as const;

export type UnitQuantity = keyof typeof UNIT_CHOICES;
export type UnitPreset = (typeof UNIT_PRESETS)[number];

export const website = {
  index: {
    title: 'Website',
    blurb: 'The public weather sites this machine serves.',
    addButton: 'Add a website',
    columns: {
      name: 'Name',
      station: 'Station',
      status: 'Status',
      certificate: 'Certificate'
    },
    noAddress: 'No address set',
    certSet: 'Set',
    certNotSet: 'Not set',
    empty: {
      heading: 'No website yet',
      body: 'Add a website so other people can see your readings.'
    }
  },
  settings: {
    title: 'Settings',
    sections: {
      identity: 'Name and address',
      content: 'Content',
      features: 'Panels',
      app: 'Phone app',
      units: 'Units',
      danger: 'Remove'
    },
    deleteTitle: 'Remove this website?',
    deleteBody: 'The site stops being served. Your readings are untouched.',
    deleteConfirm: 'Remove the website',
    deleteButton: 'Remove this website',
    notFound: 'There is no website with that number.'
  },
  units: {
    blurb: 'How your public site shows readings. Your stored readings do not change.',
    preset: field({
      label: 'Units',
      hint: 'Pick the units your visitors know.'
    }),
    presets: {
      us: 'US (°F, mph, inches)',
      metric: 'Metric (°C, km/h, mm)',
      uk: 'UK (°C, mph, mm)',
      canada: 'Canada (°C, km/h, kPa)',
      metric_ms: 'Metric with wind in m/s'
    } satisfies Record<UnitPreset, string>,
    changeOne: 'Change one',
    changeOneHint: 'Show one kind of reading in a different unit from the rest.',
    samePreset: 'Same as the units above',
    quantities: {
      temperature: field({
        label: 'Temperature',
        hint: 'Outdoor and indoor temperature, dew point and feels-like.'
      }),
      speed: field({
        label: 'Wind',
        hint: 'Wind speed and gusts.'
      }),
      pressure: field({
        label: 'Pressure',
        hint: 'The barometer reading.'
      }),
      rain: field({
        label: 'Rain',
        hint: 'Rain totals and how hard it is raining.'
      }),
      snow: field({
        label: 'Snow',
        hint: 'Snow depth and snowfall totals.'
      }),
      distance: field({
        label: 'Lightning distance',
        hint: 'How far away lightning struck.'
      })
    } satisfies Record<UnitQuantity, FieldCopy>,
    unitNames: {
      degF: '°F',
      degC: '°C',
      mph: 'mph',
      'km/h': 'km/h',
      'm/s': 'm/s',
      kn: 'knots',
      inHg: 'inHg',
      hPa: 'hPa (millibars)',
      kPa: 'kPa',
      mmHg: 'mmHg',
      in: 'inches',
      mm: 'millimetres',
      cm: 'centimetres',
      mi: 'miles',
      km: 'kilometres'
    } satisfies Record<(typeof UNIT_CHOICES)[UnitQuantity][number], string>
  },
  extras: {
    title: 'Extras',
    radarHeading: 'Radar map',
    radarBlurb: 'Adds a radar map to your site. The radar provider needs a registration token.',
    registeredOn: (when: string) => `Registered on ${when}`,
    register: 'Register',
    reregister: 'Register again',
    turnOff: 'Turn off',
    notRegistered: 'Not registered. The radar map is hidden until it is.',
    registerFailed: 'Registration was refused. Nothing was changed.',
    registered: 'Registered.',
    jsonHeading: 'JSON data API',
    jsonOn: 'Programs that send this key can read the weather.',
    jsonOff: 'Off. Nothing can read the weather as JSON.',
    generate: 'Generate',
    jsonSaveFailed: 'The key was not saved.',
    copyBlocked:
      'This browser blocks copying on an unencrypted connection. Select the text and copy it.'
  },
  certificate: {
    title: 'Security certificate',
    blurb: 'The certificate that serves your site over https.',
    sniNote: 'Each address has its own certificate, so several sites can share one port.',
    expiresIn: (days: number) =>
      days < 0
        ? `Expired ${Math.abs(days)} days ago`
        : days === 0
          ? 'Expires today'
          : `Expires in ${days} days`,
    saveWarningNote:
      'You can save a path to a file that isn’t there yet. Problems show as warnings.',
    noCertificate: 'The site is served over http only.',
    unavailable: 'The certificate’s name and expiry date aren’t shown here yet.'
  },
  fields: {
    name: field({
      label: 'Name',
      hint: 'What you call this site here. Visitors never see it.'
    }),
    hostname: field({
      label: 'Address',
      hint: 'The hostname visitors type, for example weather.example.com.'
    }),
    pageTitle: field({
      label: 'Page title',
      hint: 'The heading at the top of the site and in the browser tab.'
    }),
    aboutHtml: field({
      label: 'About this station',
      hint: 'A paragraph about your station. HTML is allowed.'
    }),
    primaryStation: field({
      label: 'Station',
      hint: 'Whose readings this site shows.'
    }),
    snowEnabled: field({
      label: 'Show snow depth',
      hint: 'Adds a snow panel, if you have a snow sensor.'
    }),
    snowStation: field({
      label: 'Snow sensor',
      hint: 'Which station carries the snow depth sensor.'
    }),
    airQualityEnabled: field({
      label: 'Show air quality',
      hint: 'Adds an air-quality panel, if you have an air-quality sensor.'
    }),
    airQualityStation: field({
      label: 'Air-quality sensor',
      hint: 'Which station carries the air-quality sensor.'
    }),
    appleAppId: field({
      label: 'Apple app ID',
      hint: 'Shows an install banner for the phone app on iPhones. Leave empty for none.'
    }),
    isPortal: field({
      label: 'Portal page',
      hint: 'Lists every station instead of showing one.'
    }),
    isDefaultTls: field({
      label: 'Use for unmatched addresses',
      hint: 'Serve this site for any address no other site claims.'
    }),
    tlsCertPath: field({
      label: 'Certificate file',
      hint: 'Full path to the PEM certificate chain on this machine.'
    }),
    jsonApiKey: field({
      label: 'JSON data API key',
      hint: "Lets a display or script read this website's weather as JSON at /data/v2, sending this key in an X-API-Key header. Leave empty to keep it off. The website itself doesn't need it."
    }),
    radarToken: field({
      label: 'Registration token',
      hint: 'The token the radar provider issued for this address.'
    }),
    tlsKeyPath: field({
      label: 'Private key file',
      hint: 'Full path to the PEM private key on this machine.'
    })
  } satisfies Record<string, FieldCopy>
};
