// Test all selected native packages in one process. A test process per
// package cannot detect exhaustion of the loader's static TLS space.
import { execFileSync } from 'node:child_process'

const packages = process.argv.slice(2)
for (const order of [packages, [...packages].reverse()]) {
  execFileSync(process.execPath, ['-e', 'for (const dir of process.argv.slice(1)) require("./" + dir)', ...order], {
    stdio: 'inherit',
  })
}
