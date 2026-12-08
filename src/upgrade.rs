//! Build the proposal that upgrades a relay chain and its system parachains.

use crate::*;
use parity_scale_codec::Decode;

/// What to upgrade.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpgradeInput {
	/// The relay chain whose governance will enact the upgrade: Polkadot or Kusama.
	pub relay: Network,
	/// Each chain to upgrade and the hash of its new runtime, in the order they should appear in
	/// the batch.
	pub runtimes: Vec<(Network, [u8; 32])>,
	/// An additional, encoded Asset Hub call to execute in the same batch.
	pub additional: Option<Vec<u8>>,
}

/// Build the proposal: a `system.authorize_upgrade` for each chain, sent over XCM from Asset Hub
/// where needed, all in a `utility.force_batch`. The result is an Asset Hub call.
pub fn build_upgrade(input: UpgradeInput) -> Result<CallInfo, Error> {
	let asset_hub = asset_hub_of(&input.relay)?;
	let mut authorizations = Vec::with_capacity(input.runtimes.len());
	for (network, code_hash) in &input.runtimes {
		if network.is_kusama() != input.relay.is_kusama() {
			return Err(Error::NotInRelayFamily {
				relay: input.relay.clone(),
				network: network.clone(),
			});
		}
		authorizations.push(authorize_upgrade_call(network, *code_hash));
	}
	let additional = input.additional.map(|bytes| CallInfo::from_bytes(&bytes, asset_hub));
	batch_calls(&input.relay, authorizations, additional)
}

// The Asset Hub on which a relay chain's governance runs.
fn asset_hub_of(relay: &Network) -> Result<Network, Error> {
	match relay {
		Network::Polkadot => Ok(Network::PolkadotAssetHub),
		Network::Kusama => Ok(Network::KusamaAssetHub),
		_ => Err(Error::NotARelayChain),
	}
}

/// Convert a semver version (e.g. "1.2.3") to an integer runtime version (e.g. 1002003).
///
/// The version must be exactly three numbers separated by dots. The minor and patch versions
/// must be below 1000, since each gets three digits of the runtime version.
pub fn semver_to_intver(semver: &str) -> Result<String, Error> {
	// M.m.p => M_mmm_ppp
	let parts = semver.split('.').collect::<Vec<_>>();
	let [major, minor, patch] = parts[..] else {
		return Err(Error::NotSemver);
	};
	let is_number = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
	if !(is_number(major) && is_number(minor) && is_number(patch)) {
		return Err(Error::NotSemver);
	}
	// Leading zeros do not make a number larger, so the length is checked without them.
	let digits = |part: &str| part.trim_start_matches('0').len();
	if digits(minor) > 3 || digits(patch) > 3 {
		return Err(Error::VersionOutOfRange);
	}
	let (major, minor, patch) = (
		major.parse::<u32>().map_err(|_| Error::VersionOutOfRange)?,
		minor.parse::<u32>().map_err(|_| Error::VersionOutOfRange)?,
		patch.parse::<u32>().map_err(|_| Error::VersionOutOfRange)?,
	);

	Ok(format!("{major}{minor:03}{patch:03}"))
}

/// The file name of a chain's runtime blob in a Fellowship release, e.g.
/// `asset-hub-polkadot_runtime-v2005002.compact.compressed.wasm`. The `version` is the semver of
/// the release, with or without a leading `v`.
pub fn runtime_file_name(network: &Network, version: &str) -> Result<String, Error> {
	let name = network.runtime_name();
	let runtime_version = semver_to_intver(version.trim_start_matches('v'))?;
	Ok(format!("{name}_runtime-v{runtime_version}.compact.compressed.wasm"))
}

/// Substrate zstd-compressed blob magic (`sp_maybe_compressed_blob::ZSTD_PREFIX`).
const ZSTD_PREFIX: [u8; 8] = [82, 188, 83, 118, 70, 219, 142, 5];

/// The most that a runtime may decompress to, as in Substrate
/// (`sp_maybe_compressed_blob::CODE_BLOB_BOMB_LIMIT`).
const DECOMPRESSED_LIMIT: usize = 50 * 1024 * 1024;

/// Check that `blob` looks like a compressed Substrate runtime (unless `skip_checks`), and return
/// its `blake2_256` hash, which is the code hash to authorize.
pub fn check_and_hash_runtime(blob: &[u8], skip_checks: bool) -> Result<[u8; 32], Error> {
	if !skip_checks {
		if !blob.starts_with(&ZSTD_PREFIX) {
			return Err(Error::RuntimeNotCompressed);
		}
		let size = blob.len();
		if !(100 * 1024..=10 * 1024 * 1024).contains(&size) {
			return Err(Error::RuntimeSize(size));
		}
	}
	Ok(blake2_256(blob))
}

/// The version that a runtime declares: the part of it that `system.apply_authorized_upgrade`
/// checks, when the upgrade was authorized with `system.authorize_upgrade`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeVersion {
	/// The name of the runtime, e.g. `statemint` for Polkadot Asset Hub. The chain refuses a
	/// runtime whose name differs from its own.
	pub spec_name: String,
	/// The version of the runtime, e.g. 2006000. The chain refuses a runtime whose version is not
	/// higher than its own.
	pub spec_version: u32,
}

/// Read the version that a runtime declares in its `runtime_version` custom section. The chain
/// reads it from there when it checks an upgrade, so this is the version it will compare with its
/// own. `blob` is the runtime as it is authorized and applied: zstd-compressed with the Substrate
/// prefix, or plain Wasm.
///
/// If the chain can read a version from `blob`, this is that version. It is not checked that the
/// chain can load the runtime: For some malformed runtimes this returns a version where the chain
/// reads none and refuses the upgrade, such as a module that does not parse in full, or one whose
/// `runtime_version` section is malformed after `spec_version`.
pub fn read_runtime_version(blob: &[u8]) -> Result<RuntimeVersion, Error> {
	read_runtime_version_within(blob, DECOMPRESSED_LIMIT)
}

// `read_runtime_version`, with the limit on the decompressed size as a parameter for the tests.
pub(crate) fn read_runtime_version_within(
	blob: &[u8],
	limit: usize,
) -> Result<RuntimeVersion, Error> {
	let wasm = decompress(blob, limit)?;
	let mut section = custom_section(&wasm, "runtime_version")?.ok_or(Error::NoRuntimeVersion)?;
	let mut decode = || -> Result<RuntimeVersion, parity_scale_codec::Error> {
		// The fields of `sp_version::RuntimeVersion`, in order, up to `spec_version`.
		let spec_name = String::decode(&mut section)?;
		let _impl_name = String::decode(&mut section)?;
		let _authoring_version = u32::decode(&mut section)?;
		let spec_version = u32::decode(&mut section)?;
		Ok(RuntimeVersion { spec_name, spec_version })
	};
	decode().map_err(|_| Error::UndecodableRuntimeVersion)
}

// The largest window that the zstd decoder of Substrate accepts, which is zstd's default
// (`ZSTD_WINDOWLOG_LIMIT_DEFAULT`). Runtimes from releases declare exactly this.
const MAX_WINDOW: u64 = 1 << 27;

// The Wasm in `blob`, decompressed if it has the prefix of a compressed runtime, as Substrate does.
//
// The decoder here is not the one that Substrate uses, so what the two may disagree on is refused:
// anything but a single frame, and a frame that the decoder of Substrate would refuse but this one
// would not. It also keeps the memory used in bounds: This decoder holds a whole window of output
// before it gives any, so a frame that declares a large window could otherwise decompress far past
// `limit` before the limit is checked.
fn decompress(blob: &[u8], limit: usize) -> Result<std::borrow::Cow<'_, [u8]>, Error> {
	use ruzstd::decoding::StreamingDecoder;
	use std::io::Read;

	let Some(mut stream) = blob.strip_prefix(&ZSTD_PREFIX) else {
		return Ok(blob.into());
	};
	let header = frame_header(stream)?;
	if header.content_size.is_some_and(|size| size > limit as u64) {
		return Err(Error::RuntimeTooLarge);
	}
	if header.window_size > MAX_WINDOW {
		return Err(Error::RuntimeNotDecompressible);
	}
	let mut wasm = Vec::new();
	{
		let mut decoder =
			StreamingDecoder::new(&mut stream).map_err(|_| Error::RuntimeNotDecompressible)?;
		// One byte more than the limit tells a runtime that is too large from one that just fits.
		(&mut decoder)
			.take(limit as u64 + 1)
			.read_to_end(&mut wasm)
			.map_err(|_| Error::RuntimeNotDecompressible)?;
		if wasm.len() > limit {
			return Err(Error::RuntimeTooLarge);
		}
		// This decoder checks neither the size that the frame declares nor its checksum.
		if header.content_size.is_some_and(|size| size != wasm.len() as u64) {
			return Err(Error::RuntimeNotDecompressible);
		}
		let frame = &decoder.decoder;
		if header.checksum
			&& (frame.get_checksum_from_data().is_none()
				|| frame.get_checksum_from_data() != frame.get_calculated_checksum())
		{
			return Err(Error::RuntimeNotDecompressible);
		}
	}
	// Substrate writes one zstd frame. Anything after it would be read by the chain, but not here.
	if !stream.is_empty() {
		return Err(Error::RuntimeNotDecompressible);
	}
	Ok(wasm.into())
}

// What the header of a zstd frame declares, as far as it matters here.
struct FrameHeader {
	// The output that the decoder must keep, to refer back to.
	window_size: u64,
	// The size of the output, if the frame declares it.
	content_size: Option<u64>,
	// Whether a checksum of the output follows the frame.
	checksum: bool,
}

// The header of the zstd frame at the start of `frame` (RFC 8878, section 3.1.1.1). Refuses a frame
// that the decoder of Substrate refuses for its header: one that sets the reserved bit, or that
// needs a dictionary.
fn frame_header(frame: &[u8]) -> Result<FrameHeader, Error> {
	let mut rest =
		frame.strip_prefix(&[0x28, 0xb5, 0x2f, 0xfd]).ok_or(Error::RuntimeNotDecompressible)?;
	// The next `n` bytes, as a little-endian number.
	let mut next = |n: usize| -> Result<u64, Error> {
		if rest.len() < n {
			return Err(Error::RuntimeNotDecompressible);
		}
		let (bytes, after) = rest.split_at(n);
		rest = after;
		Ok(bytes.iter().rev().fold(0, |number, &byte| (number << 8) | u64::from(byte)))
	};
	let descriptor = next(1)?;
	if descriptor & 0x08 != 0 {
		return Err(Error::RuntimeNotDecompressible);
	}
	let single_segment = descriptor & 0x20 != 0;
	let window_size = if single_segment {
		None
	} else {
		let window = next(1)?;
		let base = 1u64 << (10 + (window >> 3));
		Some(base + base / 8 * (window & 7))
	};
	let dictionary = next([0, 1, 2, 4][(descriptor & 3) as usize])?;
	if dictionary != 0 {
		return Err(Error::RuntimeNotDecompressible);
	}
	let content_size = match (descriptor >> 6, single_segment) {
		(0, false) => None,
		(0, true) => Some(next(1)?),
		(1, _) => Some(next(2)? + 256),
		(2, _) => Some(next(4)?),
		_ => Some(next(8)?),
	};
	Ok(FrameHeader {
		// A frame in a single segment declares its size, and its window is as large.
		window_size: window_size.or(content_size).unwrap_or_default(),
		content_size,
		checksum: descriptor & 0x04 != 0,
	})
}

// The contents of the first custom section of a Wasm module with the given name, which is the one
// that Substrate reads. Every section is walked, so that a module cut short is noticed.
fn custom_section<'a>(wasm: &'a [u8], name: &str) -> Result<Option<&'a [u8]>, Error> {
	// The magic number and version 1 of the binary format.
	let mut rest = wasm.strip_prefix(b"\0asm\x01\0\0\0").ok_or(Error::NotWasm)?;
	let mut found = None;
	while let Some((&id, after_id)) = rest.split_first() {
		rest = after_id;
		let size = read_leb128_u32(&mut rest)? as usize;
		if size > rest.len() {
			return Err(Error::NotWasm);
		}
		let (mut payload, after) = rest.split_at(size);
		rest = after;
		// Section 0 is a custom section: a name, then the contents.
		if id == 0 && found.is_none() {
			let length = read_leb128_u32(&mut payload)? as usize;
			if length > payload.len() {
				return Err(Error::NotWasm);
			}
			let (section_name, contents) = payload.split_at(length);
			if section_name == name.as_bytes() {
				found = Some(contents);
			}
		}
	}
	Ok(found)
}

// An unsigned LEB128 number of at most 32 bits, as Wasm writes sizes and lengths.
fn read_leb128_u32(bytes: &mut &[u8]) -> Result<u32, Error> {
	let mut value: u64 = 0;
	for i in 0..5 {
		let (&byte, rest) = bytes.split_first().ok_or(Error::NotWasm)?;
		*bytes = rest;
		value |= u64::from(byte & 0x7f) << (7 * i);
		if byte & 0x80 == 0 {
			return u32::try_from(value).map_err(|_| Error::NotWasm);
		}
	}
	Err(Error::NotWasm)
}

/// Construct the `system.authorize_upgrade` call that will execute on a given chain.
pub fn authorize_upgrade_call(network: &Network, code_hash: [u8; 32]) -> CallInfo {
	macro_rules! authorize_upgrade {
		($module:ident, $call_ty:ident, $network_variant:ident) => {{
			use $module::runtime_types::frame_system::pallet::Call as SystemCall;
			CallInfo::from_runtime_call(NetworkRuntimeCall::$network_variant($call_ty::System(
				SystemCall::authorize_upgrade { code_hash: H256(code_hash) },
			)))
		}};
	}

	match network {
		Network::Kusama => authorize_upgrade!(kusama_relay, KusamaRuntimeCall, Kusama),
		Network::KusamaAssetHub =>
			authorize_upgrade!(kusama_asset_hub, KusamaAssetHubRuntimeCall, KusamaAssetHub),
		Network::KusamaBridgeHub =>
			authorize_upgrade!(kusama_bridge_hub, KusamaBridgeHubRuntimeCall, KusamaBridgeHub),
		Network::KusamaPeople =>
			authorize_upgrade!(kusama_people, KusamaPeopleRuntimeCall, KusamaPeople),
		Network::KusamaCoretime =>
			authorize_upgrade!(kusama_coretime, KusamaCoretimeRuntimeCall, KusamaCoretime),
		Network::KusamaEncointer =>
			authorize_upgrade!(kusama_encointer, KusamaEncointerRuntimeCall, KusamaEncointer),
		Network::Polkadot => authorize_upgrade!(polkadot_relay, PolkadotRuntimeCall, Polkadot),
		Network::PolkadotAssetHub =>
			authorize_upgrade!(polkadot_asset_hub, PolkadotAssetHubRuntimeCall, PolkadotAssetHub),
		Network::PolkadotCollectives =>
			authorize_upgrade!(polkadot_collectives, CollectivesRuntimeCall, PolkadotCollectives),
		Network::PolkadotBridgeHub =>
			authorize_upgrade!(polkadot_bridge_hub, PolkadotBridgeHubRuntimeCall, PolkadotBridgeHub),
		Network::PolkadotPeople =>
			authorize_upgrade!(polkadot_people, PolkadotPeopleRuntimeCall, PolkadotPeople),
		Network::PolkadotCoretime =>
			authorize_upgrade!(polkadot_coretime, PolkadotCoretimeRuntimeCall, PolkadotCoretime),
		Network::PolkadotBulletin =>
			authorize_upgrade!(polkadot_bulletin, PolkadotBulletinRuntimeCall, PolkadotBulletin),
	}
}

// Take the authorization calls for each chain, and batch them into one call that can be executed
// on the relay chain's Asset Hub. The call returned here is the proposal to put to referendum.
pub(crate) fn batch_calls(
	relay: &Network,
	calls: Vec<CallInfo>,
	additional: Option<CallInfo>,
) -> Result<CallInfo, Error> {
	match relay {
		Network::Kusama => construct_kusama_batch(calls, additional),
		Network::Polkadot => construct_polkadot_batch(calls, additional),
		_ => Err(Error::NotARelayChain),
	}
}

// Construct the batch needed on Kusama.
fn construct_kusama_batch(
	calls: Vec<CallInfo>,
	additional: Option<CallInfo>,
) -> Result<CallInfo, Error> {
	use kusama_asset_hub::runtime_types::{
		pallet_utility::pallet::Call as UtilityCall, xcm::v3::OriginKind,
	};

	let mut batch_calls = Vec::new();
	for auth in calls {
		if matches!(auth.network, Network::KusamaAssetHub) {
			batch_calls.push(auth.get_kusama_asset_hub_call()?);
		} else {
			let send_auth = send_from_kusama_asset_hub(&auth, OriginKind::Superuser);
			batch_calls.push(send_auth);
		}
	}
	if let Some(a) = additional {
		batch_calls.push(a.get_kusama_asset_hub_call()?)
	}
	match batch_calls.len() {
		0 => Err(Error::NoCalls),
		1 => Ok(CallInfo::from_runtime_call(NetworkRuntimeCall::KusamaAssetHub(
			batch_calls.remove(0),
		))),
		_ => Ok(CallInfo::from_runtime_call(NetworkRuntimeCall::KusamaAssetHub(
			KusamaAssetHubRuntimeCall::Utility(UtilityCall::force_batch { calls: batch_calls }),
		))),
	}
}

// Construct the batch needed on Polkadot.
fn construct_polkadot_batch(
	calls: Vec<CallInfo>,
	additional: Option<CallInfo>,
) -> Result<CallInfo, Error> {
	use polkadot_asset_hub::runtime_types::{
		pallet_utility::pallet::Call as UtilityCall, xcm::v3::OriginKind,
	};

	let mut batch_calls = Vec::new();
	for auth in calls {
		if matches!(auth.network, Network::PolkadotAssetHub) {
			batch_calls.push(auth.get_polkadot_asset_hub_call()?);
		} else {
			let send_auth = send_from_polkadot_asset_hub(&auth, OriginKind::Superuser);
			batch_calls.push(send_auth);
		}
	}
	if let Some(a) = additional {
		batch_calls.push(a.get_polkadot_asset_hub_call()?)
	}
	match batch_calls.len() {
		0 => Err(Error::NoCalls),
		1 => Ok(CallInfo::from_runtime_call(NetworkRuntimeCall::PolkadotAssetHub(
			batch_calls.remove(0),
		))),
		_ => Ok(CallInfo::from_runtime_call(NetworkRuntimeCall::PolkadotAssetHub(
			PolkadotAssetHubRuntimeCall::Utility(UtilityCall::force_batch { calls: batch_calls }),
		))),
	}
}
