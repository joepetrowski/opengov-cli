use crate::Network;
use std::fmt;

/// Everything that can go wrong when building calls from user input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
	/// The string is not the runtime name of a supported network.
	UnknownNetwork(String),
	/// A relay network was expected: `polkadot` or `kusama`.
	NotARelayChain,
	/// The track is not one that referenda can be submitted on: the name is not that of a track,
	/// the network does not have the track, or the origin has no track.
	UnsupportedTrack,
	/// The version is not of the form `major.minor.patch`.
	NotSemver,
	/// A minor or patch version of 1000 or more (or a major version too large to be a number),
	/// which cannot be written as a runtime version.
	VersionOutOfRange,
	/// The proposal is empty.
	EmptyProposal,
	/// The string is not valid hex.
	InvalidHex(String),
	/// A hash that is not 32 bytes long.
	InvalidHashLength(usize),
	/// Both an `at` and an `after` enactment time were given.
	BothAtAndAfter,
	/// The Fellowship proposal is too long to inline, and the Kusama Relay Chain has no preimage
	/// pallet to fall back to. Carries the proposal's length in bytes.
	InlineLimitExceeded(u32),
	/// The Polkadot Fellowship was requested for something other than a Kusama `WhitelistedCaller`
	/// referendum.
	FellowshipNotSupported,
	/// The runtime blob does not start with the zstd prefix of a compressed Substrate runtime.
	RuntimeNotCompressed,
	/// The runtime blob has an implausible size. Carries the size in bytes.
	RuntimeSize(usize),
	/// The runtime blob has the prefix of a compressed runtime, but is not a single zstd frame that
	/// the decoder of Substrate would decompress.
	RuntimeNotDecompressible,
	/// The runtime blob decompresses to more than Substrate accepts.
	RuntimeTooLarge,
	/// The runtime is not a Wasm module.
	NotWasm,
	/// The runtime has no `runtime_version` custom section.
	NoRuntimeVersion,
	/// The `runtime_version` custom section of the runtime does not decode.
	UndecodableRuntimeVersion,
	/// The bytes do not decode as a call of this network.
	UndecodableCall(Network),
	/// A call for one network was used where a call for another was needed.
	WrongNetwork { expected: Network, found: Network },
	/// A network that does not belong to the relay chain being upgraded.
	NotInRelayFamily { relay: Network, network: Network },
	/// There is nothing to put in the proposal.
	NoCalls,
}

impl fmt::Display for Error {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Error::UnknownNetwork(name) => write!(f, "`{name}` is not a supported network"),
			Error::NotARelayChain => write!(f, "`network` must be `polkadot` or `kusama`"),
			Error::UnsupportedTrack => write!(
				f,
				"Unsupported track! Tracks should be in the form `general-admin` or `generaladmin`, \
				 and must exist on the network."
			),
			Error::NotSemver => write!(f, "not semver"),
			Error::VersionOutOfRange =>
				write!(f, "the minor and patch versions must each be below 1000"),
			Error::EmptyProposal => write!(f, "the proposal is empty"),
			Error::InvalidHex(input) => write!(f, "`{input}` is not valid hex"),
			Error::InvalidHashLength(len) => write!(f, "expected a 32 byte hash, got {len} bytes"),
			Error::BothAtAndAfter => write!(
				f,
				"\nBoth `At` and `After` dispatch times provided. You can only use one.\n"
			),
			Error::InlineLimitExceeded(len) => write!(
				f,
				"Fellowship proposal exceeds Inline limit of 128 bytes ({len} bytes). There is no \
				 longer a preimage pallet on Kusama Relay Chain, try again as a root ref."
			),
			Error::FellowshipNotSupported => write!(
				f,
				"`--fellowship polkadot` is only supported with `--network kusama --track \
				 whitelistedcaller`."
			),
			Error::RuntimeNotCompressed =>
				write!(f, "not a zstd-compressed Substrate runtime blob"),
			Error::RuntimeSize(size) =>
				write!(f, "{size} bytes; expected between 100 KiB and 10 MiB"),
			Error::RuntimeNotDecompressible =>
				write!(f, "the runtime is not a single zstd frame that Substrate decompresses"),
			Error::RuntimeTooLarge => write!(f, "the runtime decompresses to more than 50 MiB"),
			Error::NotWasm => write!(f, "the runtime is not a Wasm module"),
			Error::NoRuntimeVersion => write!(f, "the runtime has no `runtime_version` section"),
			Error::UndecodableRuntimeVersion =>
				write!(f, "the `runtime_version` section of the runtime does not decode"),
			Error::UndecodableCall(network) =>
				write!(f, "the bytes do not decode as a `{}` call", network.runtime_name()),
			Error::WrongNetwork { expected, found } => write!(
				f,
				"expected a `{}` call, got a `{}` call",
				expected.runtime_name(),
				found.runtime_name()
			),
			Error::NotInRelayFamily { relay, network } => write!(
				f,
				"`{}` is not upgraded by `{}` governance",
				network.runtime_name(),
				relay.runtime_name()
			),
			Error::NoCalls => write!(f, "no calls"),
		}
	}
}

impl std::error::Error for Error {}
