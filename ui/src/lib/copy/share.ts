import { field, type FieldCopy } from './types';

/**
 * The destinations, named by what they are to the operator. "APRS / CWOP" keeps its own
 * words: a person configuring it has a callsign and a passcode.
 */
export interface DestinationCopy {
  /** The `service` value the API uses. */
  readonly service: string;
  readonly label: string;
  readonly href: string;
  readonly summary: string;
}

export const destinations: readonly DestinationCopy[] = [
  {
    service: 'wunderground',
    label: 'Weather Underground',
    href: '/share/weather-underground',
    summary: 'Send your readings to wunderground.com.'
  },
  {
    service: 'pwsweather',
    label: 'PWS Weather',
    href: '/share/pws-weather',
    summary: 'Send your readings to pwsweather.com.'
  },
  {
    service: 'aprs',
    label: 'APRS / CWOP',
    href: '/share/aprs',
    summary: 'Beacon your readings over APRS-IS or a radio.'
  },
  {
    service: 'mqtt',
    label: 'Home Assistant',
    href: '/share/home-assistant',
    summary: 'Show your stations in Home Assistant, through its MQTT broker.'
  }
];

export const share = {
  index: {
    title: 'Sharing',
    blurb: 'Where your readings go besides your own website.',
    columns: {
      destination: 'Service',
      station: 'Station',
      enabled: 'On',
      status: 'State',
      lastSent: 'Last sent'
    },
    setUp: 'Set up',
    toggleLabel: (service: string) => `Send to ${service}`,
    forecastsLabel: 'Forecasts & alerts',
    forecastsSummary: 'Show forecasts and weather alerts on your website.',
    notSetUpHeading: 'Not set up yet',
    forecastsHref: '/share/forecasts'
  },
  /** Shown at the top of a page whose service is held up by something else. */
  waiting: {
    title: (what: string) => `Waiting for ${what}`,
    body: 'This starts on its own once that is fixed. You can still change the settings.',
    open: 'Go there'
  },
  upload: {
    back: 'Sharing',
    globalSection: 'Account',
    perStationSection: 'Stations',
    lastError: 'Last error',
    addStation: 'Add a station',
    passwordStored: 'A password is stored. Leave empty to keep it.',
    noStations: 'No stations yet.',
    stationColumn: 'Station',
    stationIdFor: (station: string) => `Station ID for ${station}`,
    intervalWarning: (seconds: number) =>
      `This service asks for no more than one upload every ${seconds} seconds. It may refuse this.`,
    rejectedNote:
      "A rejected upload isn't always a bad setting: the service may be down, or the station ID not registered yet."
  },
  aprs: {
    beaconSection: 'Beacon',
    transportSection: 'Send over',
    passcodeStored: 'A passcode is stored. Leave empty to keep it.',
    intervalWarning: 'APRS asks for no more than one beacon every 300 seconds.',
    noCallsigns: 'No station has a callsign yet. Set one on the station’s settings page.',
    stationsLink: 'Stations',
    choosePort: 'Choose a port',
    beaconIt: 'Beacon',
    beaconFor: (station: string) => `Beacon ${station}`,
    transports: [
      { value: 'aprs-is', label: 'APRS-IS', hint: 'Over the internet.' },
      { value: 'kiss-serial', label: 'TNC by cable', hint: 'A radio TNC on a serial port.' },
      { value: 'kiss-tcp', label: 'TNC on the network', hint: 'A radio TNC reached by host:port.' }
    ]
  },
  forecasts: {
    title: 'Forecasts & alerts',
    blurb: 'A forecast for your website, from Aeris Weather.',
    secretStored: 'A secret is stored. Leave empty to keep it.',
    stationsSection: 'Stations',
    stationsHint: 'A forecast uses the coordinates on the station’s settings page.',
    noStations: 'No stations yet.'
  },
  fields: {
    enabled: field({
      label: 'Send my readings',
      hint: 'Turn off to stop sending without losing the settings.'
    }),
    fetchEnabled: field({
      label: 'Fetch forecasts',
      hint: 'Turn off to stop fetching without losing the settings.'
    }),
    stationId: field({
      label: 'Station ID',
      hint: 'The ID the weather service issued for each station. Leave empty to not send it.'
    }),
    apiKey: field({
      label: 'Password',
      hint: 'The upload password or API key the weather service issued.'
    }),
    apiEndpoint: field({
      label: 'Upload address',
      hint: 'Leave empty unless the service gave you a different address.'
    }),
    interval: field({
      label: 'Upload interval',
      hint: 'Seconds between uploads.'
    }),
    beaconInterval: field({
      label: 'Beacon interval',
      hint: 'Seconds between beacons. APRS asks for 300 or more.'
    }),
    callsign: field({
      label: 'Callsign',
      hint: 'Your amateur-radio or CWOP callsign, as issued.'
    }),
    passcode: field({
      label: 'Passcode',
      hint: 'The numeric APRS-IS passcode for your callsign.',
      more: "If you don't have one, your station can still receive but not transmit."
    }),
    symbolTable: field({
      label: 'Symbol table',
      hint: "'/' is the primary table."
    }),
    symbolCode: field({
      label: 'Symbol',
      hint: "'_' is a weather station."
    }),
    comment: field({
      label: 'Comment',
      hint: 'A short line sent with each beacon, such as your website address.'
    }),
    aprsTransport: field({
      label: 'Send over',
      hint: 'APRS-IS sends over the internet. A TNC sends over the radio.'
    }),
    aprsServer: field({
      label: 'APRS-IS server',
      hint: 'Leave as it is unless you have a reason to change it.'
    }),
    kissSerialDevice: field({
      label: 'TNC serial port',
      hint: 'The port the TNC is plugged into.'
    }),
    kissSerialBaud: field({
      label: 'Baud rate',
      hint: 'Most KISS TNCs use 9600.'
    }),
    kissTcpAddress: field({
      label: 'TNC network address',
      hint: 'host:port of the TNC.'
    }),
    kissPath: field({
      label: 'Digipeater path',
      hint: 'WIDE1-1 is the usual answer.'
    }),
    kissDestination: field({
      label: 'Destination',
      hint: 'The AX.25 destination callsign. APRS is the usual answer.'
    }),
    clientId: field({
      label: 'Client ID',
      hint: 'From your Aeris Weather account.',
      more: 'Saving does not check the account details. If they are wrong, fetching fails and the state at the top of this page says so.'
    }),
    clientSecret: field({
      label: 'Client secret',
      hint: 'From your Aeris Weather account.'
    }),
    forecastEndpoint: field({
      label: 'Address',
      hint: 'Leave empty unless Aeris Weather gave you a different address.'
    }),
    refreshInterval: field({
      label: 'Refresh interval',
      hint: 'Seconds between fetches, for both forecasts; at least 3600. Leave empty to refresh the hourly forecast every 15 minutes and the 10-day forecast every 6 hours.'
    })
  } satisfies Record<string, FieldCopy>
};

export const mqtt = {
  back: 'Sharing',
  found: (host: string) => `Found Home Assistant at ${host}.`,
  notFound: 'Home Assistant did not answer on this network. Type its address.',
  test: 'Test',
  testing: 'Testing…',
  passwordStored: 'A password is stored. Leave empty to keep it.',
  stationsSection: 'Stations',
  advancedSection: 'Advanced',
  allStations: 'Send every station',
  intervalTooShort: (seconds: number) => `The shortest interval is ${seconds} seconds.`,
  fields: {
    enabled: field({
      label: 'On',
      hint: 'Turning this off removes the stations from Home Assistant.'
    }),
    host: field({
      label: 'Broker address',
      hint: 'Usually homeassistant.local, where the Mosquitto add-on runs.'
    }),
    port: field({ label: 'Port', hint: '1883, or 8883 with a secure connection.' }),
    tls: field({
      label: 'Secure connection',
      hint: 'Only if your broker has a certificate from a public authority.'
    }),
    username: field({
      label: 'Username',
      hint: 'The Home Assistant user you made for ModernWeather.'
    }),
    password: field({ label: 'Password', hint: "That user's password." }),
    interval: field({
      label: 'Send every (seconds)',
      hint: 'How often Home Assistant gets new readings. At least 5.'
    }),
    staleAfter: field({
      label: 'Unavailable after (seconds)',
      hint: 'A station silent this long shows as unavailable.'
    }),
    topicPrefix: field({
      label: 'Topic prefix',
      hint: 'Change only if two ModernWeather servers share one broker.'
    }),
    discoveryPrefix: field({
      label: 'Discovery prefix',
      hint: "Home Assistant's MQTT discovery prefix. Usually homeassistant."
    })
  }
};
