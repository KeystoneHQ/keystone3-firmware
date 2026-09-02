use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use serde_json::{from_slice, from_value, Value};

#[cfg(feature = "aptos")]
use ur_registry::aptos::aptos_sign_request::AptosSignRequest;
#[cfg(feature = "arweave")]
use ur_registry::arweave::arweave_sign_request::{ArweaveSignRequest, SignType};
#[cfg(feature = "avalanche")]
use ur_registry::avalanche::avax_sign_request::AvaxSignRequest;
#[cfg(feature = "bitcoin")]
use ur_registry::bitcoin::btc_sign_request::BtcSignRequest;
use ur_registry::bytes::Bytes;
#[cfg(feature = "cardano")]
use ur_registry::cardano::cardano_catalyst_voting_registration::CardanoCatalystVotingRegistrationRequest;
#[cfg(feature = "cardano")]
use ur_registry::cardano::cardano_sign_cip8_data_request::CardanoSignCip8DataRequest;
#[cfg(feature = "cardano")]
use ur_registry::cardano::cardano_sign_data_request::CardanoSignDataRequest;
#[cfg(feature = "cardano")]
use ur_registry::cardano::cardano_sign_request::CardanoSignRequest;
#[cfg(feature = "cardano")]
use ur_registry::cardano::cardano_sign_tx_hash_request::CardanoSignTxHashRequest;
#[cfg(feature = "cosmos")]
use ur_registry::cosmos::cosmos_sign_request::CosmosSignRequest;
#[cfg(feature = "cosmos")]
use ur_registry::cosmos::evm_sign_request::EvmSignRequest;
use ur_registry::crypto_account::CryptoAccount;
use ur_registry::crypto_psbt::CryptoPSBT;
use ur_registry::crypto_psbt_extend::CryptoPSBTExtend;
use ur_registry::error::URError;
#[cfg(feature = "ethereum")]
use ur_registry::ethereum::eth_sign_request;
#[cfg(feature = "ethereum")]
use ur_registry::ethereum::eth_sign_request::EthSignRequest;
use ur_registry::extend::crypto_multi_accounts::CryptoMultiAccounts;
#[cfg(not(feature = "btc-only"))]
use ur_registry::extend::qr_hardware_call::{CallType, QRHardwareCall};
#[cfg(feature = "iota")]
use ur_registry::iota::iota_sign_hash_request::IotaSignHashRequest;
#[cfg(feature = "iota")]
use ur_registry::iota::iota_sign_request::IotaSignRequest;
#[cfg(feature = "multi-coins")]
use ur_registry::keystone::keystone_sign_request::KeystoneSignRequest;
#[cfg(feature = "monero")]
use ur_registry::monero::{xmr_output::XmrOutput, xmr_txunsigned::XmrTxUnsigned};
#[cfg(feature = "near")]
use ur_registry::near::near_sign_request::NearSignRequest;
use ur_registry::pb::protobuf_parser::{parse_protobuf, unzip};
use ur_registry::pb::protoc;
use ur_registry::pb::protoc::Base;
#[cfg(feature = "solana")]
use ur_registry::solana::sol_sign_request::SolSignRequest;
#[cfg(feature = "stellar")]
use ur_registry::stellar::stellar_sign_request::{SignType as StellarSignType, StellarSignRequest};
#[cfg(feature = "sui")]
use ur_registry::sui::sui_sign_hash_request::SuiSignHashRequest;
#[cfg(feature = "sui")]
use ur_registry::sui::sui_sign_request::SuiSignRequest;
#[cfg(feature = "ton")]
use ur_registry::ton::ton_sign_request::{DataType, TonSignRequest};
#[cfg(feature = "tron")]
use ur_registry::tron::tron_sign_request::TronSignRequest;
#[cfg(feature = "zcash")]
use ur_registry::zcash::zcash_pczt::ZcashPczt;
#[cfg(feature = "zcash_cypherpunk")]
use ur_registry::zcash::zcash_sign_batch::ZcashSignBatch;

use super::ur::ViewType;

pub trait InferViewType {
    fn infer(&self) -> Result<ViewType, URError> {
        Ok(ViewType::ViewTypeUnKnown)
    }
}

impl InferViewType for CryptoPSBT {
    fn infer(&self) -> Result<ViewType, URError> {
        Ok(ViewType::BtcTx)
    }
}

#[cfg(feature = "multi-coins")]
impl InferViewType for CryptoPSBTExtend {
    fn infer(&self) -> Result<ViewType, URError> {
        match self.get_coin_id() {
            Some(2) => Ok(ViewType::LtcTx),
            Some(3) => Ok(ViewType::DogeTx),
            Some(5) => Ok(ViewType::DashTx),
            Some(145) => Ok(ViewType::BchTx),
            _ => Ok(ViewType::BtcTx),
        }
    }
}

impl InferViewType for CryptoMultiAccounts {
    // ToDo
    fn infer(&self) -> Result<ViewType, URError> {
        Ok(ViewType::ViewTypeUnKnown)
    }
}

#[cfg(feature = "btc-only")]
impl InferViewType for CryptoAccount {
    fn infer(&self) -> Result<ViewType, URError> {
        Ok(ViewType::MultisigCryptoImportXpub)
    }
}

#[cfg(not(feature = "btc-only"))]
impl InferViewType for CryptoAccount {
    fn infer(&self) -> Result<ViewType, URError> {
        Ok(ViewType::ViewTypeUnKnown)
    }
}

#[cfg(feature = "ethereum")]
impl InferViewType for EthSignRequest {
    fn infer(&self) -> Result<ViewType, URError> {
        match self.get_data_type() {
            eth_sign_request::DataType::Transaction
            | eth_sign_request::DataType::TypedTransaction => Ok(ViewType::EthTx),
            eth_sign_request::DataType::TypedData => Ok(ViewType::EthTypedData),
            eth_sign_request::DataType::PersonalMessage => Ok(ViewType::EthPersonalMessage),
        }
    }
}

#[cfg(feature = "cosmos")]
impl InferViewType for CosmosSignRequest {
    fn infer(&self) -> Result<ViewType, URError> {
        Ok(ViewType::CosmosTx)
    }
}

#[cfg(feature = "cosmos")]
impl InferViewType for EvmSignRequest {
    fn infer(&self) -> Result<ViewType, URError> {
        Ok(ViewType::CosmosEvmTx)
    }
}

#[cfg(feature = "sui")]
impl InferViewType for SuiSignRequest {
    fn infer(&self) -> Result<ViewType, URError> {
        Ok(ViewType::SuiTx)
    }
}

#[cfg(feature = "iota")]
impl InferViewType for IotaSignRequest {
    fn infer(&self) -> Result<ViewType, URError> {
        Ok(ViewType::IotaTx)
    }
}

#[cfg(feature = "iota")]
impl InferViewType for IotaSignHashRequest {
    fn infer(&self) -> Result<ViewType, URError> {
        Ok(ViewType::IotaSignMessageHash)
    }
}

#[cfg(feature = "sui")]
impl InferViewType for SuiSignHashRequest {
    fn infer(&self) -> Result<ViewType, URError> {
        Ok(ViewType::SuiSignMessageHash)
    }
}

#[cfg(feature = "stellar")]
impl InferViewType for StellarSignRequest {
    fn infer(&self) -> Result<ViewType, URError> {
        match self.get_sign_type() {
            StellarSignType::Transaction => Ok(ViewType::StellarTx),
            StellarSignType::TransactionHash => Ok(ViewType::StellarHash),
            _ => Ok(ViewType::StellarTx),
        }
    }
}

#[cfg(feature = "arweave")]
impl InferViewType for ArweaveSignRequest {
    fn infer(&self) -> Result<ViewType, URError> {
        match self.get_sign_type() {
            SignType::Transaction => Ok(ViewType::ArweaveTx),
            SignType::Message => Ok(ViewType::ArweaveMessage),
            SignType::DataItem => Ok(ViewType::ArweaveDataItem),
        }
    }
}

#[cfg(feature = "ton")]
impl InferViewType for TonSignRequest {
    fn infer(&self) -> Result<ViewType, URError> {
        match self.get_data_type() {
            DataType::Transaction => Ok(ViewType::TonTx),
            DataType::SignProof => Ok(ViewType::TonSignProof),
        }
    }
}

#[cfg(feature = "aptos")]
impl InferViewType for AptosSignRequest {
    fn infer(&self) -> Result<ViewType, URError> {
        Ok(ViewType::AptosTx)
    }
}

#[cfg(feature = "zcash")]
impl InferViewType for ZcashPczt {
    fn infer(&self) -> Result<ViewType, URError> {
        Ok(ViewType::ZcashTx)
    }
}

#[cfg(feature = "zcash_cypherpunk")]
impl InferViewType for ZcashSignBatch {
    fn infer(&self) -> Result<ViewType, URError> {
        Ok(ViewType::ZcashBatchTx)
    }
}

#[cfg(feature = "avalanche")]
impl InferViewType for AvaxSignRequest {
    fn infer(&self) -> Result<ViewType, URError> {
        Ok(ViewType::AvaxTx)
    }
}

#[cfg(feature = "tron")]
impl InferViewType for TronSignRequest {
    fn infer(&self) -> Result<ViewType, URError> {
        match self.get_data_type() {
            ur_registry::tron::tron_sign_request::DataType::Transaction => Ok(ViewType::TronTx),
            ur_registry::tron::tron_sign_request::DataType::PersonalMessage => {
                Ok(ViewType::TronPersonalMessage)
            }
        }
    }
}

fn get_view_type_from_keystone(bytes: Vec<u8>) -> Result<ViewType, URError> {
    let unzip_data = unzip(bytes)
        .map_err(|_| URError::NotSupportURTypeError("bytes can not unzip".to_string()))?;
    let base: Base = parse_protobuf(unzip_data)
        .map_err(|_| URError::NotSupportURTypeError("invalid protobuf".to_string()))?;
    let payload = base
        .data
        .ok_or(URError::NotSupportURTypeError("empty payload".to_string()))?;
    let result = match payload.content {
        Some(protoc::payload::Content::SignTx(sign_tx_content)) => {
            #[cfg(feature = "bitcoin")]
            if app_bitcoin::network::is_legacy_utxo_transaction(&sign_tx_content) {
                if !app_bitcoin::network::is_supported_legacy_utxo_transaction(&sign_tx_content) {
                    return Err(URError::NotSupportURTypeError(
                        app_bitcoin::network::UNSUPPORTED_LEGACY_UTXO_MESSAGE.to_string(),
                    ));
                }
                return match sign_tx_content.transaction.as_ref() {
                    #[cfg(feature = "bch")]
                    Some(protoc::sign_transaction::Transaction::BchTx(_)) => Ok(ViewType::BchTx),
                    #[cfg(feature = "dash")]
                    Some(protoc::sign_transaction::Transaction::DashTx(_)) => Ok(ViewType::DashTx),
                    #[cfg(feature = "ltc")]
                    Some(protoc::sign_transaction::Transaction::LtcTx(_)) => Ok(ViewType::LtcTx),
                    _ => Err(URError::NotSupportURTypeError(
                        app_bitcoin::network::UNSUPPORTED_LEGACY_UTXO_MESSAGE.to_string(),
                    )),
                };
            }
            match sign_tx_content.coin_code.as_str() {
                #[cfg(feature = "ethereum")]
                "ETH" => ViewType::EthTx,
                #[cfg(feature = "tron")]
                "TRON" => {
                    if let Some(protoc::sign_transaction::Transaction::TronTx(tx)) =
                        sign_tx_content.transaction
                    {
                        if tx.memo.starts_with("=:") || tx.memo.to_uppercase().starts_with("SWAP:")
                        {
                            ViewType::TronSwapTx
                        } else {
                            ViewType::TronTx
                        }
                    } else {
                        ViewType::TronTx
                    }
                }
                _ => {
                    return Err(URError::ProtobufDecodeError(format!(
                        "invalid coin_code {:?}",
                        sign_tx_content.coin_code
                    )));
                }
            }
        }
        _ => {
            return Err(URError::ProtobufDecodeError(
                "invalid payload content".to_string(),
            ));
        }
    };
    Ok(result)
}

#[cfg(feature = "multi-coins")]
impl InferViewType for KeystoneSignRequest {
    fn infer(&self) -> Result<ViewType, URError> {
        get_view_type_from_keystone(self.get_sign_data())
    }
}

impl InferViewType for Bytes {
    fn infer(&self) -> Result<ViewType, URError> {
        match from_slice::<Value>(self.get_bytes().as_slice()) {
            // XRPTx or WebAuth
            Ok(_v) => {
                if let Some(_type) = _v.pointer("/data/type") {
                    let contract_name: String = from_value(_type.clone())
                        .map_err(|e| URError::UrDecodeError(format!("invalid data, {e}")))?;
                    if contract_name.eq("webAuth") {
                        return Ok(ViewType::WebAuthResult);
                    }
                }
                #[cfg(feature = "xrp")]
                return Ok(ViewType::XRPTx);
                #[cfg(not(feature = "xrp"))]
                return Err(URError::UrDecodeError("invalid data".to_string()));
            }
            #[cfg(feature = "multi-coins")]
            Err(_e) => {
                let view_type = get_view_type_from_keystone(self.get_bytes())?;
                match view_type {
                    ViewType::BtcNativeSegwitTx
                    | ViewType::BtcSegwitTx
                    | ViewType::BtcLegacyTx
                    | ViewType::LtcTx
                    | ViewType::DogeTx
                    | ViewType::DashTx
                    | ViewType::BchTx
                    | ViewType::EthTx => Err(URError::NotSupportURTypeError(
                        "bitcoin-family and ethereum transactions are not supported via ur:bytes"
                            .to_string(),
                    )),
                    _ => Ok(view_type),
                }
            }
            #[cfg(feature = "btc-only")]
            Err(_e) => {
                if app_bitcoin::multi_sig::wallet::is_valid_xpub_config(&self) {
                    return Ok(ViewType::MultisigBytesImportXpub);
                }
                if app_bitcoin::multi_sig::wallet::is_valid_wallet_config(&self) {
                    return Ok(ViewType::MultisigWalletImport);
                }
                Err(URError::NotSupportURTypeError(
                    "bitcoin transactions are not supported via ur:bytes".to_string(),
                ))
            }
            #[cfg(all(feature = "cypherpunk", not(feature = "btc-only")))]
            Err(_e) => {
                // The wallet descriptor is plain text, so it arrives as `ur:bytes` rather
                // than a registry type of its own.
                if let Ok(text) = alloc::string::String::from_utf8(self.get_bytes()) {
                    if app_zcash::multi_sig::wallet::is_valid_wallet_descriptor(
                        &zcash_vendor::zcash_protocol::consensus::MAIN_NETWORK,
                        &text,
                    ) || app_zcash::multi_sig::wallet::is_valid_wallet_descriptor(
                        &zcash_vendor::zcash_protocol::consensus::TEST_NETWORK,
                        &text,
                    ) {
                        return Ok(ViewType::ZcashMultisigWalletImport);
                    }
                }
                Err(URError::UrDecodeError("invalid data".to_string()))
            }
            #[cfg(not(any(
                feature = "btc-only",
                feature = "multi-coins",
                feature = "cypherpunk"
            )))]
            Err(_e) => Err(URError::UrDecodeError("invalid data".to_string())),
        }
    }
}

#[cfg(feature = "bitcoin")]
impl InferViewType for BtcSignRequest {
    fn infer(&self) -> Result<ViewType, URError> {
        Ok(ViewType::BtcMsg)
    }
}

#[cfg(feature = "solana")]
impl InferViewType for SolSignRequest {
    fn infer(&self) -> Result<ViewType, URError> {
        match app_solana::classify_payload(&self.get_sign_data()) {
            app_solana::SolanaPayloadType::Transaction
            | app_solana::SolanaPayloadType::MalformedTransaction => Ok(ViewType::SolanaTx),
            app_solana::SolanaPayloadType::Message => Ok(ViewType::SolanaMessage),
        }
    }
}

#[cfg(feature = "near")]
impl InferViewType for NearSignRequest {
    fn infer(&self) -> Result<ViewType, URError> {
        Ok(ViewType::NearTx)
    }
}

#[cfg(feature = "cardano")]
impl InferViewType for CardanoSignRequest {
    fn infer(&self) -> Result<ViewType, URError> {
        Ok(ViewType::CardanoTx)
    }
}

#[cfg(feature = "cardano")]
impl InferViewType for CardanoSignTxHashRequest {
    fn infer(&self) -> Result<ViewType, URError> {
        Ok(ViewType::CardanoSignTxHash)
    }
}

#[cfg(feature = "cardano")]
impl InferViewType for CardanoSignDataRequest {
    fn infer(&self) -> Result<ViewType, URError> {
        Ok(ViewType::CardanoSignData)
    }
}

#[cfg(feature = "cardano")]
impl InferViewType for CardanoCatalystVotingRegistrationRequest {
    fn infer(&self) -> Result<ViewType, URError> {
        Ok(ViewType::CardanoCatalystVotingRegistration)
    }
}

#[cfg(feature = "cardano")]
impl InferViewType for CardanoSignCip8DataRequest {
    fn infer(&self) -> Result<ViewType, URError> {
        Ok(ViewType::CardanoSignCip8Data)
    }
}

#[cfg(feature = "monero")]
impl InferViewType for XmrOutput {
    fn infer(&self) -> Result<ViewType, URError> {
        Ok(ViewType::XmrOutput)
    }
}

#[cfg(feature = "monero")]
impl InferViewType for XmrTxUnsigned {
    fn infer(&self) -> Result<ViewType, URError> {
        Ok(ViewType::XmrTxUnsigned)
    }
}

#[cfg(not(feature = "btc-only"))]
impl InferViewType for QRHardwareCall {
    fn infer(&self) -> Result<ViewType, URError> {
        match self.get_call_type() {
            CallType::KeyDerivation => Ok(ViewType::KeyDerivationRequest),
            #[cfg(feature = "multi-coins")]
            CallType::DeriveContextHash => Ok(ViewType::DeriveContextHashRequest),
            #[cfg(not(feature = "multi-coins"))]
            CallType::DeriveContextHash => Err(URError::NotSupportURTypeError(
                "derive-context-hash is only supported on multi-coins".to_string(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "multi-coins")]
    #[test]
    fn dash_psbt_extend_uses_coin_id_five() {
        use super::CryptoPSBTExtend;
        let request = CryptoPSBTExtend::try_from(hex::decode("a20142aabb0205").unwrap()).unwrap();
        assert_eq!(request.get_coin_id(), Some(5));
        assert!(matches!(request.infer(), Ok(ViewType::DashTx)));
    }

    #[cfg(feature = "solana")]
    #[test]
    fn solana_view_type_follows_the_payload_not_the_type_hint() {
        use super::{InferViewType, SolSignRequest, ViewType};
        use ur_registry::solana::sol_sign_request::SignType;
        let dataset: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/fixtures/solana-security.json"))
                .unwrap();
        for fixture in dataset["fixtures"].as_array().unwrap() {
            let mut decoder = ur::Decoder::default();
            for frame in fixture["ur"].as_array().unwrap() {
                decoder
                    .receive(&frame.as_str().unwrap().to_lowercase())
                    .unwrap();
            }
            let mut request =
                SolSignRequest::try_from(decoder.message().unwrap().unwrap()).unwrap();
            let expected = match app_solana::classify_payload(&request.get_sign_data()) {
                app_solana::SolanaPayloadType::Message => ViewType::SolanaMessage,
                app_solana::SolanaPayloadType::Transaction
                | app_solana::SolanaPayloadType::MalformedTransaction => ViewType::SolanaTx,
            };
            assert_eq!(
                request.infer().ok().as_ref(),
                Some(&expected),
                "{}",
                fixture["id"]
            );
            request.set_sign_type(match request.get_sign_type() {
                SignType::Transaction => SignType::Message,
                SignType::Message => SignType::Transaction,
            });
            assert_eq!(
                request.infer().ok().as_ref(),
                Some(&expected),
                "type hint changed the view type of {}",
                fixture["id"]
            );
        }
    }
    use alloc::vec::Vec;

    use hex::FromHex;
    use ur_registry::bytes::Bytes;

    use super::InferViewType;
    use crate::common::ur::ViewType;

    #[cfg(feature = "ltc")]
    #[test]
    fn test_reject_ltc_keystone_bytes() {
        {
            //ltc legacy
            let crypto = Bytes::new(
                Vec::from_hex("1f8b0800000000000003558dbb4a03411846b36be192266baa902a2c8212583233ffdc162ccc0d63349268306837333b2b1875558c0979061fc0c242ec051b0b0b5b0b3bc156b0147d005bd30a1f070e1cf83c379feb9dd7d3d896bae7e9456ad2a3e2a7ebb9794f20d16c36783d7873b3739bfd7a7e9131ce12442124dcaa902a2dc32851101a3086608b2dc4b498293d7e3dddfda2654f5fbbdeeb82ff5e2e66825b27bbaa58a48d564a598cf54c4052a096c4334a42c1320b11610c63c60d5560a5b442c70669a264c239f84e713d5b43444422a20a4b6c1281ad8a88c51a04274c01235672c18d4418255881e1d6628230301dc78831008349e1e5fedb0b72c7151a2d55c85205cd5641e5301b74d6b8185407fbfcb0795c8dc4e660d4dc6ef787b59a386d75d2dde4e0d0ff7cb8720a9920535e99e583eaeede683c9d801e9eb5b6366abd8bbdc664e7723a1df346efa43d4efd9b9f8ff98213e43affcf4acfdd3f9997819c79010000").unwrap()
            );
            assert!(InferViewType::infer(&crypto).is_err());
        }
    }
}
