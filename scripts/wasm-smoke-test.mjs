// Check that the wasm package built by `wasm-pack` loads in a JavaScript host and returns the
// same bytes as the Rust tests assert (see src/tests.rs).
//
// Usage: node scripts/wasm-smoke-test.mjs [pkg directory]
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const pkg = resolve(process.argv[2] ?? 'pkg');
const wasm = await import(pathToFileURL(join(pkg, 'opengov.js')));
await wasm.default({ module_or_path: readFileSync(join(pkg, 'opengov_bg.wasm')) });

// build-upgrade: a Bulletin-only upgrade with a stand-in runtime.
assert.equal(
	wasm.runtime_file_name('bulletin-polkadot', 'v2.5.3'),
	'bulletin-polkadot_runtime-v2005003.compact.compressed.wasm',
);
const runtime = new TextEncoder().encode('fake runtime bulletin-polkadot');
assert.throws(() => wasm.check_and_hash_runtime(runtime, false), /not a zstd-compressed/);
const code_hash = wasm.check_and_hash_runtime(runtime, true);
const upgrade = wasm.build_upgrade({
	relay: 'polkadot',
	runtimes: [{ network: 'bulletin-polkadot', code_hash }],
});
assert.equal(upgrade.network, 'asset-hub-polkadot');
assert.equal(
	upgrade.encoded,
	'0x1f0005010100c90f05082f0000060200880009d71d8efe5e48431864aa41d98b6d40bc5f2bcda4253b33dc4913810bac323c80',
);
assert.throws(() => wasm.build_upgrade({ relay: 'westend', runtimes: [] }), /must be `polkadot` or `kusama`/);

// read-runtime-version: a plain module whose only section declares Polkadot Asset Hub 2.6.0.
const text = (string) => [...new TextEncoder().encode(string)];
const u32 = (n) => [n & 0xff, (n >> 8) & 0xff, (n >> 16) & 0xff, n >>> 24];
const scaleText = (string) => [string.length << 2, ...text(string)];
const version = [
	...scaleText('statemint'), ...scaleText('statemint'), ...u32(1), ...u32(2006000), ...u32(0),
	0, ...u32(26), 1,
];
const custom = [15, ...text('runtime_version'), ...version];
const module = new Uint8Array([0, ...text('asm'), 1, 0, 0, 0, 0, custom.length, ...custom]);
assert.deepEqual(wasm.read_runtime_version(module), { spec_name: 'statemint', spec_version: 2006000 });
assert.throws(() => wasm.read_runtime_version(runtime), /not a Wasm module/);

// submit-referendum: `system.remark("opengov-submit test")` on the Whitelisted Caller track.
const calls = wasm.referendum_calls({
	proposal: '0x00004c6f70656e676f762d7375626d69742074657374',
	network: 'polkadot',
	track: 'whitelistedcaller',
	dispatch: { after: 10 },
});
assert.deepEqual(
	{
		fellowship_preimage: calls.fellowship_preimage,
		fellowship_referendum: [calls.fellowship_referendum.network, calls.fellowship_referendum.encoded],
		public_preimage: [calls.public_preimage.network, calls.public_preimage.encoded],
		public_referendum: [calls.public_referendum.network, calls.public_referendum.encoded],
		public_preimage_bytes: calls.public_preimage_bytes,
		public_preimage_hash: calls.public_preimage_hash,
		public_preimage_len: calls.public_preimage_len,
		whitelisted_call_hash: calls.whitelisted_call_hash,
	},
	{
		fellowship_preimage: null,
		fellowship_referendum: [
			'collectives-polkadot',
			'0x3d003e0201cc1f0005010100a10f05082f00000603008840008821e8db19b8e34b62ee8bc618a5ed3eecb9761d7d81349b00aa5ce5dfca2534010a000000',
		],
		public_preimage: [
			'asset-hub-polkadot',
			'0x050060400300004c6f70656e676f762d7375626d69742074657374',
		],
		public_referendum: [
			'asset-hub-polkadot',
			'0x3e003f0d02a322f65fd03ba368587f997b14e306211f6fb3c30b06a5be472f2f96b3b27e1e18000000010a000000',
		],
		public_preimage_bytes: '0x400300004c6f70656e676f762d7375626d69742074657374',
		public_preimage_hash: '0xa322f65fd03ba368587f997b14e306211f6fb3c30b06a5be472f2f96b3b27e1e',
		public_preimage_len: 24,
		whitelisted_call_hash: '0x8821e8db19b8e34b62ee8bc618a5ed3eecb9761d7d81349b00aa5ce5dfca2534',
	},
);
assert.throws(
	() => wasm.referendum_calls({ proposal: '0x0000', network: 'polkadot', track: 'nonsense', dispatch: { after: 10 } }),
	/Unsupported track/,
);

// A track without a Fellowship part: the preimage is the proposal itself, and the referendum
// names the origin of the track. Technical Maintenance is origin 15 of Polkadot Asset Hub's
// `Origins` pallet, and is not a track on Kusama.
const maintenance = {
	proposal: '0x00004c6f70656e676f762d7375626d69742074657374',
	track: 'technical-maintenance',
	dispatch: { after: 10 },
};
assert.deepEqual(wasm.referendum_calls({ ...maintenance, network: 'polkadot' }), {
	fellowship_preimage: null,
	fellowship_referendum: null,
	public_preimage: {
		network: 'asset-hub-polkadot',
		encoded: '0x05005800004c6f70656e676f762d7375626d69742074657374',
		hash: '0xda59965cc551811d19f06c418c1cf4e9bb6c695b01230b141ef92d8b212523a5',
	},
	public_referendum: {
		network: 'asset-hub-polkadot',
		encoded: '0x3e003f0f028821e8db19b8e34b62ee8bc618a5ed3eecb9761d7d81349b00aa5ce5dfca253416000000010a000000',
		hash: '0xe85491a20d6dd6a5d278257951e0814beab0275100eca1ea6170bb9d5ec59b7c',
	},
	public_preimage_bytes: '0x00004c6f70656e676f762d7375626d69742074657374',
	public_preimage_hash: '0x8821e8db19b8e34b62ee8bc618a5ed3eecb9761d7d81349b00aa5ce5dfca2534',
	public_preimage_len: 22,
	whitelisted_call_hash: null,
});
assert.throws(
	() => wasm.referendum_calls({ ...maintenance, network: 'kusama' }),
	/Unsupported track/,
);

console.log('wasm package OK');
