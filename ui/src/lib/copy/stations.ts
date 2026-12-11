import { field, type FieldCopy } from './types';

/** The §0.7 step-2 chooser: what kind, and the one line that tells them which to pick. */
export interface StationKindCopy {
  readonly kind: string;
  readonly label: string;
  readonly how: string;
}

/**
 * The kinds, in the order §0.7 lists them.
 *
 * `kind` is `stations.type`, and the **six** values its `CHECK` constraint admits -- in
 * the frozen contract's spelling, which is what makes `weatherlink-live` hyphenated and
 * `ambient-customized` and `campbellscientific` not. A seventh spelling here is a 422 on
 * every create, and the schema's own comment says why the names cannot be tidied: writing
 * `campbell` would make M7-4's configuration migration a silent contract break.
 *
 * §0.7's chooser has a seventh row, "Another ModernWeather", and it is **not** a station
 * type: a received station is an `ingest` row plus whatever a peer registers, which is why
 * the schema's `CHECK` excludes `grpcreceiver` by name. The row is still offered, because
 * it is what the operator is looking for -- it just goes to the page that configures the
 * pairing, which is where §0.6 puts it.
 */
export const stationKinds: readonly StationKindCopy[] = [
  { kind: 'davis', label: 'Davis Vantage Pro or Vue', how: 'Connects by cable or over your network' },
  { kind: 'weatherlink-live', label: 'Davis WeatherLink Live', how: 'Connects over your network' },
  {
    kind: 'campbellscientific',
    label: 'Campbell Scientific logger',
    how: 'Connects by cable or over your network'
  },
  { kind: 'ambient-customized', label: 'Ambient Weather station', how: 'Sends its readings to this machine' },
  {
    kind: 'airgradient',
    label: 'AirGradient air-quality sensor',
    how: 'Connects over your network'
  },
  { kind: 'snowgauge', label: 'Snow depth sensor', how: 'Connects over your network' }
];

/**
 * §0.7's seventh row, which is a link rather than a type.
 *
 * Offered in the chooser because "another ModernWeather" is a thing an operator has and
 * looks for here. It is configured as a pairing, not as a station, so the row navigates
 * instead of selecting.
 */
export const receivedFromPeer = {
  label: 'Another ModernWeather',
  how: 'Sends readings from another install',
  href: '/data-storage/receive',
  note: 'Set up under Storage. Its stations then appear here on their own.'
} as const;

/** `Extra temperature 1` .. `Extra temperature 7`, and the like. */
const numbered = (name: string, label: string, count: number) =>
  Array.from({ length: count }, (_, i) => ({ name: `${name}${i + 1}`, label: `${label} ${i + 1}` }));

/**
 * The readings a snow gauge may use as its nearby thermometer, the outdoor one first.
 *
 * The same list the save accepts (`is_reference_temperature` in `mw-api-mgmt`), with the
 * metric registry's labels. Written out rather than imported from `generated/ts/metrics.ts`
 * because that would ship the whole registry in the bundle; a unit test holds the two
 * together.
 */
export const referenceTemperatures: readonly { name: string; label: string }[] = [
  { name: 'out_temp', label: 'Temperature' },
  ...numbered('extra_temp', 'Extra temperature', 7),
  ...numbered('temp', 'Temperature sensor', 10)
];

export const stations = {
  list: {
    title: 'Weather stations',
    addButton: 'Add a station',
    columns: {
      name: 'Station',
      kind: 'Type',
      collecting: 'Collecting readings',
      status: 'State',
      lastReading: 'Last reading'
    },
    receivedFrom: (peer: string) => `Received from ${peer}`,
    receivedNote: 'Edit it on the install that sends it.',
    stopTitle: 'Stop collecting readings?',
    stopBody: (name: string) =>
      `${name} stays set up and its saved readings are kept. Nothing new arrives until you turn it back on.`,
    stopConfirm: 'Stop collecting',
    empty: {
      heading: 'No weather stations yet',
      body: 'Add a station to start collecting readings.',
      action: 'Add a station'
    }
  },
  add: {
    title: 'Add a station',
    chooserTitle: 'What kind of weather station do you have?',
    change: 'Change',
    noSerialPorts: 'No serial ports found. Check the USB cable, or connect over the network.',
    chooseNetworkInstead: 'Use the network instead',
    testFirst: 'Test connection',
  },
  settings: {
    title: 'Settings',
    sections: {
      identity: 'Station',
      connection: 'Connection',
      location: 'Location',
      calibration: 'Adjustments',
      sharing: 'Shared with',
      remove: 'Remove'
    },
    sharedWithNone: 'Not shared with any weather service.',
    removeButton: 'Remove station',
    removeHint: 'Saved readings are kept.',
    notFound: 'There is no station by that name.',
    deleteTitle: 'Remove this station?',
    deleteBody: 'Saved readings are kept. Nothing new arrives from it.',
    deleteConfirm: 'Remove the station'
  },
  status: {
    device: {
      heading: 'What the gauge reports',
      intro: 'Read from the gauge when this page opened.',
      baseDistance: 'Calibrated distance to the ground',
      depth: 'Depth it last worked out',
      calibration: 'Calibration',
      firmware: 'Firmware',
      signal: 'Signal',
      slot: 'Running from',
      notCalibrated: 'Not calibrated yet',
      sensor: 'Sensor',
      sensorOk: 'Reporting',
      unreachable: 'The gauge did not answer.',
      calibrateHint: 'Calibrate on the gauge’s own web page. Depth starts with the next reading.',
      reread: 'Read it again'
    },
    title: 'Status',
    notCollecting: 'Not collecting',
    livePanelHeading: 'Live readings',
    noReadingsYet: 'No readings yet.',
    noReadingsDiagnostic:
      'Nothing has arrived since you opened this page. Check the connection, then the activity log.',
    checkActivity: 'Open the activity log',
    lastReading: (ago: string) => `Last reading ${ago}`,
    counters: 'Activity'
  },
  thermometer: {
    none: 'None'
  },
  diagnostics: {
    title: 'Diagnostics',
    current: 'What it reports now',
    nothingRunning: 'Nothing is running for this station yet.',
    perStationLog: 'Show this station in the activity log',
    showError: 'Show the error',
  },
  fields: {
    name: field({
      label: 'Name',
      hint: 'Shown on your website and in the phone app.'
    }),
    key: field({
      label: 'Short name',
      hint: 'Used in web addresses. Lower-case letters, digits and dashes.'
    }),
    collecting: field({
      label: 'Collecting readings',
      hint: 'Turn off to stop reading from it without removing it.',
      more: 'This is saved, so it stays off after a restart. Readings already saved are kept.'
    }),
    transport: field({
      label: 'How it connects',
      hint: 'By cable, or over the network.'
    }),
    host: field({
      label: 'Address',
      hint: 'Hostname or IP address on your network.'
    }),
    port: field({
      label: 'Port',
      hint: 'Davis network bridges usually use 22222.'
    }),
    device: field({
      label: 'Serial port',
      hint: 'Pick the one that names your adapter.',
      more: 'Names like /dev/ttyUSB0 can swap between reboots when two adapters are plugged in. Choose the stable name when one is offered.'
    }),
    baud: field({
      label: 'Baud rate',
      hint: 'Davis consoles use 19200.'
    }),
    mount: field({
      label: 'Where it sends to',
      hint: 'The path on this machine the station posts its readings to.'
    }),
    url: field({
      label: 'Address to read from',
      hint: 'The full address the sensor answers on, such as http://192.168.1.40'
    }),
    pollInterval: field({
      label: 'How often to read',
      hint: 'Seconds between reads.'
    }),
    latitude: field({
      label: 'Latitude',
      hint: 'Decimal degrees, north positive.',
      more: 'Sunrise, sunset and the clear-sky solar maximum on your website come from it.'
    }),
    longitude: field({
      label: 'Longitude',
      hint: 'Decimal degrees, east positive. North America is negative.',
      more: 'A degree off moves sunrise and sunset by four minutes. Check the minus sign.'
    }),
    altitude: field({
      label: 'Altitude',
      hint: 'Above sea level. Used for sea-level pressure.'
    }),
    timezone: field({
      label: 'Time zone',
      hint: "Decides when 'today' starts for daily rain and snow totals."
    }),
    windDirCorrection: field({
      label: 'Wind direction correction',
      hint: "Add this if the vane doesn't point true north. Leave at 0 if it does.",
      more: 'A misaligned vane reads wrong by the same amount on every reading, and nothing else can tell.'
    }),
    snowBaseDistance: field({
      label: 'Base snow distance',
      hint: 'From the sensor down to bare ground. Leave empty if the gauge reports depth.',
      more: 'Set this on the gauge’s own web page when you can. This box is only for a gauge that reports a distance and no depth.'
    }),
    snowSeasonAdjustment: field({
      label: 'Snow missed by the sensor',
      hint: 'Inches to add to this season’s total.',
      more: 'For snow that fell before the sensor was measuring. It is added to the season total only, not to today or the current depth. Seasons end on 1 October; type it again to carry it into a new season.'
    }),
    snowReferenceStation: field({
      label: 'Nearby thermometer',
      hint: 'A station with an outdoor thermometer near the snow sensor.',
      more: 'Snow sensors sometimes read low for a few hours and then recover. When the depth drops and then climbs well past where it was, the temperature tells melting followed by new snow apart from a sensor glitch. Without a thermometer, that climb is counted as new snow from the lowest point.'
    }),
    snowReferenceMetric: field({
      label: 'Which reading',
      hint: 'Leave it on Temperature unless that station uses another sensor for outdoor air.'
    }),
    sensorMapping: field({
      label: 'Which sensor is which',
      hint: 'Which transmitter on the WeatherLink Live carries which sensors.'
    }),
    presentedKey: field({
      label: 'Station identifier',
      hint: 'The name this station sends with its readings.'
    })
  } satisfies Record<string, FieldCopy>
};
