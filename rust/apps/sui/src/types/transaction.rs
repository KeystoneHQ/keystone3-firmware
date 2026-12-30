use alloc::vec::Vec;
use serde::{Deserialize, Deserializer, Serialize};
use sui_transaction_types_core::{ChainIdentifier, GasData, SuiAddress, TransactionKind};

#[derive(Debug, Serialize, Deserialize)]
pub enum SuiTransactionData {
    V1 {
        kind: TransactionKind,
        sender: SuiAddress,
        gas_data: GasData,
        expiration: Expiration,
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Expiration {
    None,
    Epoch(u64),
    ValidDuring {
        min_epoch: Option<u64>,
        max_epoch: Option<u64>,
        min_timestamp: Option<u64>,
        max_timestamp: Option<u64>,
        chain: ChainIdentifier,
        nonce: u32,
    },
    Validity {
        min_epoch: Option<u64>,
        max_epoch: Option<u64>,
        min_timestamp: Option<u64>,
        max_timestamp: Option<u64>,
        chain: ChainIdentifier,
        nonce: u32,
        allowed_proposers: Option<AllowedProposers>,
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AllowedProposers {
    epoch: u64,
    #[serde(deserialize_with = "proposer_indices")]
    proposers: Vec<u32>,
}

fn proposer_indices<'de, D: Deserializer<'de>>(de: D) -> Result<Vec<u32>, D::Error> {
    let indices = Vec::<u32>::deserialize(de)?;
    if indices.is_empty() || indices.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(serde::de::Error::custom("invalid Sui proposer indices"));
    }
    Ok(indices)
}

#[cfg(test)]
mod tests {
    use crate::{parse_intent, parse_iota_intent, Intent};
    use alloc::vec::Vec;

    fn transfer() -> Vec<u8> {
        hex::decode(concat!(
            "00000000000200202222222222222222222222222222222222222222222222222222222222222222",
            "02000065cd1d00000000000700000000000000000000000000000000000000000000000000000000",
            "00000002037375690353554900000200000000000000000000000000000000000000000000000000",
            "00000000000000020762616c616e63650c72656465656d5f66756e64730107000000000000000000",
            "00000000000000000000000000000000000000000000020373756903535549000101010000000000",
            "00000000000000000000000000000000000000000000000000000000020762616c616e63650a7365",
            "6e645f66756e64730107000000000000000000000000000000000000000000000000000000000000",
            "00020373756903535549000203000000000100001111111111111111111111111111111111111111",
            "11111111111111111111111100111111111111111111111111111111111111111111111111111111",
            "11111111116400000000000000400d03000000000003013e05000000000000013f05000000000000",
            "00002035834a8ac17ca48fb14ac8f99c17c98747e95dd07294ae41a46b382246a4499beb85b65901",
            "3e0500000000000003020000000400000008000000",
        ))
        .unwrap()
    }

    #[test]
    fn validity_transfer_round_trips_and_renders_proposers() {
        let bytes = transfer();
        let Intent::TransactionData(tx) = parse_intent(&bytes).unwrap() else {
            panic!("expected a transfer");
        };
        assert_eq!(bcs::to_bytes(&tx).unwrap(), bytes);
        let json = serde_json::to_value(&tx).unwrap();
        let validity = &json["value"]["V1"]["expiration"]["Validity"];
        assert_eq!(validity["min_epoch"], 1342);
        assert_eq!(validity["max_epoch"], 1343);
        assert_eq!(validity["allowed_proposers"]["epoch"], 1342);
        assert_eq!(
            validity["allowed_proposers"]["proposers"],
            serde_json::json!([2, 4, 8])
        );
        assert!(parse_iota_intent(&bytes).is_err());
    }

    #[test]
    fn validity_allows_absent_proposers_but_rejects_malformed_lists() {
        let bytes = transfer();
        assert!(parse_intent(&bytes[..bytes.len() - 1]).is_err());

        let proposers = bcs::to_bytes(&vec![2_u32, 4, 8]).unwrap();
        let prefix = bytes.strip_suffix(proposers.as_slice()).unwrap();
        for invalid in [vec![], vec![2_u32, 2], vec![2, 1]] {
            let mut malformed = prefix.to_vec();
            malformed.extend(bcs::to_bytes(&invalid).unwrap());
            assert!(parse_intent(&malformed).is_err());
        }

        let mut absent = prefix
            .strip_suffix(&1342_u64.to_le_bytes())
            .unwrap()
            .to_vec();
        assert_eq!(absent.pop(), Some(1));
        absent.push(0);
        assert!(parse_intent(&absent).is_ok());
        absent.push(0);
        assert!(parse_intent(&absent).is_err());
    }
}
