use alloc::format;
use alloc::string::String;
use thiserror;
use thiserror::Error;
use zcash_vendor::transparent;

#[cfg(feature = "cypherpunk")]
use zcash_vendor::orchard;

pub type Result<T> = core::result::Result<T, ZcashError>;

#[derive(Error, Debug, PartialEq)]
pub enum ZcashError {
    #[error("failed to generate zcash address, {0}")]
    GenerateAddressError(String),
    #[error("invalid zcash data: {0}")]
    InvalidDataError(String),
    #[error("failed to sign zcash data, {0}")]
    SigningError(String),
    #[error("invalid pczt, {0}")]
    InvalidPczt(String),
    #[error("None of inputs belong to the provided account")]
    PcztNoMyInputs,
    #[error("Bonsai needs a seed with 256 bits of entropy, such as a 24-word mnemonic")]
    BonsaiInsufficientEntropy,
    #[error("Zcash is unavailable for this wallet. SLIP39 requires 33-word shares.")]
    UnsupportedMnemonic,
    #[error("Passphrase wallets cannot share Bonsai public keys by scanning a QR code.")]
    BonsaiPassphraseKeyRequest,
    /// A P2SH input or output carries this device's seed fingerprint on a ZIP 48 path,
    /// but pays a wallet none of the imported ones reproduces. Distinct from
    /// [`ZcashError::InvalidPczt`] because the PCZT is well formed and the user can act
    /// on it — import the wallet — where a malformed one only warrants rescanning.
    #[error("transparent P2SH {0} does not pay any imported multi-sig wallet")]
    PcztNotMyMultiSigWallet(String),
    #[error("failed to parse multi-sig wallet, {0}")]
    MultiSigWalletParseError(String),
    #[error("failed to import multi-sig xpub, {0}")]
    MultiSigWalletImportXpubError(String),
    #[error("failed to create multi-sig wallet, {0}")]
    MultiSigWalletCreateError(String),
    #[error("failed to calculate multi-sig address, {0}")]
    MultiSigWalletAddressCalError(String),
    #[error("unsupported multi-sig wallet format, {0}")]
    MultiSigUnsupportedWalletFormat(String),
}

#[cfg(feature = "cypherpunk")]
impl From<orchard::pczt::ParseError> for ZcashError {
    fn from(e: orchard::pczt::ParseError) -> Self {
        Self::InvalidPczt(alloc::format!("Invalid Orchard bundle: {e:?}"))
    }
}

#[cfg(feature = "cypherpunk")]
impl From<zcash_vendor::pczt::roles::low_level_signer::OrchardParseError> for ZcashError {
    fn from(e: zcash_vendor::pczt::roles::low_level_signer::OrchardParseError) -> Self {
        Self::InvalidPczt(alloc::format!("Invalid Orchard bundle: {e:?}"))
    }
}

impl From<zcash_vendor::pczt::ValidationError> for ZcashError {
    fn from(e: zcash_vendor::pczt::ValidationError) -> Self {
        ZcashError::InvalidPczt(format!("{e:?}"))
    }
}

/// Folds the low-level signer's own failures in with the ones our signing callback
/// raises. `Error` is `#[non_exhaustive]`, so the catch-all also covers pools this
/// firmware does not build and variants added upstream later.
impl From<zcash_vendor::pczt::roles::low_level_signer::Error<ZcashError>> for ZcashError {
    fn from(e: zcash_vendor::pczt::roles::low_level_signer::Error<ZcashError>) -> Self {
        use zcash_vendor::pczt::roles::low_level_signer::Error;
        match e {
            Error::Custom(e) => e,
            Error::TransparentParse(e) => e.into(),
            Error::OrchardParse(e) => e.into(),
            other => ZcashError::SigningError(format!("{other:?}")),
        }
    }
}

impl From<transparent::pczt::ParseError> for ZcashError {
    fn from(e: transparent::pczt::ParseError) -> Self {
        Self::InvalidPczt(alloc::format!("Invalid transparent bundle: {e:?}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use alloc::string::ToString;

    #[test]
    fn test_error_display() {
        let error = ZcashError::GenerateAddressError("test error".to_string());
        assert_eq!(
            error.to_string(),
            "failed to generate zcash address, test error"
        );

        let error = ZcashError::InvalidDataError("invalid data".to_string());
        assert_eq!(error.to_string(), "invalid zcash data: invalid data");

        let error = ZcashError::SigningError("signing failed".to_string());
        assert_eq!(
            error.to_string(),
            "failed to sign zcash data, signing failed"
        );

        let error = ZcashError::InvalidPczt("invalid pczt".to_string());
        assert_eq!(error.to_string(), "invalid pczt, invalid pczt");
    }

    #[test]
    fn test_error_equality() {
        let error1 = ZcashError::GenerateAddressError("test".to_string());
        let error2 = ZcashError::GenerateAddressError("test".to_string());
        let error3 = ZcashError::GenerateAddressError("different".to_string());

        assert_eq!(error1, error2);
        assert_ne!(error1, error3);
    }

    #[test]
    fn test_error_debug() {
        let error = ZcashError::InvalidDataError("debug test".to_string());
        let debug_str = std::format!("{error:?}");
        assert!(debug_str.contains("InvalidDataError"));
        assert!(debug_str.contains("debug test"));
    }
}
