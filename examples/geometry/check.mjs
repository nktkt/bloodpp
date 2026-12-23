// node examples/geometry/check.mjs target/geometry.wasm
import { readFile } from 'node:fs/promises'
import { strict as assert } from 'node:assert'

const { instance } = await WebAssembly.instantiate(await readFile(process.argv[2]))
const { rect_area } = instance.exports
assert.equal(rect_area(13, 17), 221n)
assert.equal(rect_area(70000, 70000), 4900000000n)
console.log('WebAssembly OK')
