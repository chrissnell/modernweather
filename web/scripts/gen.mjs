// Generates protobuf-es code for the data API into src/gen.
//
// buf cannot import across two input directories, and the schema lives in two: the service in
// crates/mw-proto/proto and the generated `Values` in generated/proto. Both are copied into
// one folder first, the same pair the server's build.rs compiles.
import { cpSync, mkdirSync, rmSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
const repo = join(web, '..');
const staged = join(web, 'node_modules', '.proto');

rmSync(staged, { recursive: true, force: true });
mkdirSync(staged, { recursive: true });
cpSync(join(repo, 'crates/mw-proto/proto/data_v2.proto'), join(staged, 'data_v2.proto'));
cpSync(join(repo, 'generated/proto/data_v2_values.proto'), join(staged, 'data_v2_values.proto'));

rmSync(join(web, 'src/gen'), { recursive: true, force: true });
execFileSync('buf', ['generate', staged], { cwd: web, stdio: 'inherit' });
