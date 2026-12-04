import { field, type FieldCopy } from './types';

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
      danger: 'Remove'
    },
    deleteTitle: 'Remove this website?',
    deleteBody: 'The site stops being served. Your readings are untouched.',
    deleteConfirm: 'Remove the website',
    deleteButton: 'Remove this website',
    notFound: 'There is no website with that number.'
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
    registered: 'Registered.'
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
