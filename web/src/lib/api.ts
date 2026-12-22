import { createClient, type Client, type Transport } from '@connectrpc/connect';
import { createConnectTransport, createGrpcWebTransport } from '@connectrpc/connect-web';
import { WeatherData } from '../gen/data_v2_pb';

/**
 * The data API, as the iOS app speaks it, from the page's own origin.
 *
 * Reads go out as Connect `GET`s, which Cloudflare (or any cache in front) can keep for as
 * long as the server's `Cache-Control` says; every unary method is marked read-only in the
 * schema. The live stream is gRPC-web, which needs nothing from a proxy but plain HTTP.
 */
// Binary protobuf both ways: the server answers reads only as application/proto.
const reads = createConnectTransport({ baseUrl: location.origin, useHttpGet: true, useBinaryFormat: true });
const stream = createGrpcWebTransport({ baseUrl: location.origin, useBinaryFormat: true });

const transport: Transport = {
  unary: (...args) => reads.unary(...args),
  stream: (...args) => stream.stream(...args)
};

export const api: Client<typeof WeatherData> = createClient(WeatherData, transport);
