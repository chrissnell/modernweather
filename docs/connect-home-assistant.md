# Showing your weather station in Home Assistant

ModernWeather can send your station's readings to Home Assistant. Your station shows up as a
device, with a sensor for each thing it measures: temperature, humidity, wind, rain and the
rest. Home Assistant needs no YAML. You set this up once on ModernWeather's Sharing page.

## What you need

- Home Assistant, on the same network as ModernWeather.
- The **Mosquitto broker** add-on in Home Assistant. This is the message service the two use
  to talk.

## Steps

### 1. Install the Mosquitto broker

In Home Assistant, open **Settings → Add-ons → Add-on Store**, find **Mosquitto broker**,
and click **Install**, then **Start**. Home Assistant offers to set up the **MQTT**
integration. Accept it.

### 2. Make a Home Assistant user for ModernWeather

Open **Settings → People → Users** and click **Add user**. Name it `modernweather`, pick a
password, and turn off **Can only log in from the local network** if it is on. Mosquitto
accepts any Home Assistant user, so this is the username and password ModernWeather will use.

### 3. Fill in ModernWeather's Home Assistant page

In ModernWeather's management page, open **Sharing → Home Assistant**.

- **Broker address** is filled in for you if ModernWeather found Home Assistant on your
  network ("Found Home Assistant at …"). If it is empty, type `homeassistant.local`, or Home
  Assistant's IP address.
- Enter the **username** and **password** from step 2.
- Click **Test**. It should say **Connected.**
- Click **Save**, then confirm.

### 4. Find your station in Home Assistant

Open **Settings → Devices & services → MQTT**. Your station is listed as a device under its
name, within a minute. Click it to see its sensors.

## Check that it worked

The Home Assistant page in ModernWeather shows a green light and "Connected, last sent … ago".
In Home Assistant, the sensors change every 30 seconds.

## Troubleshooting

**"Can't reach homeassistant.local, retrying"** (amber, then red after ten minutes).
ModernWeather cannot find the broker. Check that the Mosquitto add-on is running. If
ModernWeather runs in Docker, `homeassistant.local` may not work from inside the container:
use Home Assistant's IP address instead.

**"Broker rejected the username or password"** (red). Check the user from step 2 and type the
password again. After you fix it in Home Assistant, ModernWeather tries again within five
minutes. You don't need to change anything in ModernWeather.

**"The secure connection … failed"**. Turn off **Secure connection** and use port 1883. The
Mosquitto add-on does not use a secure connection unless you set one up, and ModernWeather
only accepts certificates from a public authority.

**A station shows "Unavailable".** ModernWeather has had no reading from it for five minutes.
Check the station on ModernWeather's Stations page.

**Two ModernWeather servers on one Home Assistant.** Give each one a different **Topic
prefix** under **Advanced**, for example `modernweather` and `modernweather-barn`. Leave
**Discovery prefix** the same on both: Home Assistant listens on only one. With the same topic
prefix, each server would remove the other's stations.

**Changing the topic prefix later** leaves the stations sent under the old prefix behind in
Home Assistant. Delete them there (Settings → Devices & services → MQTT), or switch **On** off
and save before you change the prefix, then switch it back on.

## Turning it off

Switch **On** off and save. ModernWeather removes its stations from Home Assistant.
