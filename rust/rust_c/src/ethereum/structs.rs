#![allow(dead_code)]
use alloc::boxed::Box;

use super::util::{calculate_max_txn_fee, convert_wei_to_eth};
use crate::common::errors::RustCError;
use crate::common::ffi::VecFFI;
use crate::common::free::Free;
use crate::common::structs::{Response, TransactionParseResult};
use crate::common::types::{Ptr, PtrString, PtrT};
use crate::common::utils::{convert_c_char, try_convert_c_char, validate_c_char};
use crate::{free_str_ptr, free_vec, impl_c_ptr, make_free_method};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use app_ethereum::abi::{ContractData, ContractMethodParam};
use app_ethereum::erc20::encode_erc20_transfer_calldata;
use app_ethereum::structs::{ParsedEthereumTransaction, PersonalMessage, TypedData};
use core::ptr::null_mut;
use core::str::FromStr;
use itertools::Itertools;
use ur_registry::ethereum::eth_sign_request::DataType;
use ur_registry::pb::protoc::EthTx;
#[repr(C)]
pub struct DisplayETH {
    pub(crate) tx_type: PtrString,
    pub(crate) chain_id: u64,
    pub replay_protected: bool,
    pub(crate) overview: PtrT<DisplayETHOverview>,
    pub(crate) detail: PtrT<DisplayETHDetail>,
}

impl_c_ptr!(DisplayETH);

impl DisplayETH {
    pub fn set_from_address(self, from_address: String) -> DisplayETH {
        unsafe {
            let overview = &mut *self.overview;
            overview.from = convert_c_char(from_address.clone());

            let detail = &mut *self.detail;
            detail.from = convert_c_char(from_address);
        }
        self
    }
}

impl TryFrom<EthTx> for DisplayETH {
    type Error = ();
    fn try_from(eth_tx: EthTx) -> Result<Self, Self::Error> {
        let temp_from_address = "".to_string();
        // check this transaction is erc20 transaction or not
        if let Some(erc20_override) = eth_tx.r#override {
            let contract_address = erc20_override.contract_address;
            let display_tx_overview = DisplayETHOverview {
                value: convert_c_char(convert_wei_to_eth("0")),
                max_txn_fee: convert_c_char(convert_wei_to_eth(&calculate_max_txn_fee(
                    &eth_tx.gas_price,
                    &eth_tx.gas_limit,
                ))),
                gas_price: convert_c_char(eth_tx.gas_price.clone()),
                gas_limit: convert_c_char(eth_tx.gas_limit.clone()),
                from: convert_c_char(temp_from_address.clone()),
                to: convert_c_char(contract_address.clone()),
            };

            // calculate erc20 transfer inputdata
            let to = app_ethereum::H160::from_str(&eth_tx.to).unwrap();
            let amount = app_ethereum::U256::from(eth_tx.value.parse::<u64>().unwrap());
            let input_data = encode_erc20_transfer_calldata(to, amount);

            let display_tx_detail = DisplayETHDetail {
                value: convert_c_char(convert_wei_to_eth("0")),
                max_txn_fee: convert_c_char(convert_wei_to_eth(&calculate_max_txn_fee(
                    &eth_tx.gas_price,
                    &eth_tx.gas_limit,
                ))),
                max_fee: convert_c_char(eth_tx.gas_price.clone()),
                max_priority: convert_c_char(eth_tx.gas_price.clone()),
                max_fee_price: convert_c_char(eth_tx.gas_price.clone()),
                max_priority_price: convert_c_char(eth_tx.gas_price.clone()),
                gas_price: convert_c_char(eth_tx.gas_price),
                gas_limit: convert_c_char(eth_tx.gas_limit),
                from: convert_c_char(temp_from_address.clone()),
                to: convert_c_char(contract_address),
                nonce: convert_c_char(eth_tx.nonce.to_string()),
                input: convert_c_char(input_data),
            };
            let display_eth = DisplayETH {
                tx_type: convert_c_char("Legacy".to_string()),
                chain_id: 1,
                replay_protected: false,
                overview: display_tx_overview.c_ptr(),
                detail: display_tx_detail.c_ptr(),
            };
            Ok(display_eth)
        } else {
            let display_tx_overview = DisplayETHOverview {
                value: convert_c_char(convert_wei_to_eth(&eth_tx.value)),
                max_txn_fee: convert_c_char(convert_wei_to_eth(&calculate_max_txn_fee(
                    &eth_tx.gas_price,
                    &eth_tx.gas_limit,
                ))),
                gas_price: convert_c_char(eth_tx.gas_price.clone()),
                gas_limit: convert_c_char(eth_tx.gas_limit.clone()),
                from: convert_c_char(temp_from_address.clone()),
                to: convert_c_char(eth_tx.to.clone()),
            };

            let display_tx_detail = DisplayETHDetail {
                value: convert_c_char(convert_wei_to_eth(&eth_tx.value)),
                max_txn_fee: convert_c_char(convert_wei_to_eth(&calculate_max_txn_fee(
                    &eth_tx.gas_price,
                    &eth_tx.gas_limit,
                ))),
                max_fee: convert_c_char(eth_tx.gas_price.clone()),
                max_priority: convert_c_char(eth_tx.gas_price.clone()),
                max_fee_price: convert_c_char(eth_tx.gas_price.clone()),
                max_priority_price: convert_c_char(eth_tx.gas_price.clone()),
                gas_price: convert_c_char(eth_tx.gas_price),
                gas_limit: convert_c_char(eth_tx.gas_limit),
                from: convert_c_char(temp_from_address.clone()),
                to: convert_c_char(eth_tx.to),
                nonce: convert_c_char(eth_tx.nonce.to_string()),
                input: convert_c_char(eth_tx.memo),
            };
            let display_eth = DisplayETH {
                tx_type: convert_c_char("Legacy".to_string()),
                chain_id: 1,
                replay_protected: false,
                overview: display_tx_overview.c_ptr(),
                detail: display_tx_detail.c_ptr(),
            };
            Ok(display_eth)
        }
    }
}

#[repr(C)]
pub struct DisplayETHOverview {
    value: PtrString,

    max_txn_fee: PtrString,
    gas_price: PtrString,
    gas_limit: PtrString,

    from: PtrString,
    to: PtrString,
}

impl_c_ptr!(DisplayETHOverview);

impl Free for DisplayETHOverview {
    unsafe fn free(&self) {
        free_str_ptr!(self.value);
        free_str_ptr!(self.max_txn_fee);
        free_str_ptr!(self.gas_price);
        free_str_ptr!(self.gas_limit);
        free_str_ptr!(self.from);
        free_str_ptr!(self.to);
    }
}

#[repr(C)]
pub struct DisplayETHDetail {
    value: PtrString,

    max_txn_fee: PtrString,

    max_fee: PtrString,
    max_priority: PtrString,

    max_fee_price: PtrString,
    max_priority_price: PtrString,

    gas_price: PtrString,
    gas_limit: PtrString,

    from: PtrString,
    to: PtrString,

    nonce: PtrString,

    input: PtrString,
}

impl_c_ptr!(DisplayETHDetail);

impl Free for DisplayETHDetail {
    unsafe fn free(&self) {
        free_str_ptr!(self.value);
        free_str_ptr!(self.max_txn_fee);
        free_str_ptr!(self.gas_price);
        free_str_ptr!(self.gas_limit);
        free_str_ptr!(self.from);
        free_str_ptr!(self.to);
        free_str_ptr!(self.max_fee);
        free_str_ptr!(self.max_priority);
        free_str_ptr!(self.max_fee_price);
        free_str_ptr!(self.max_priority_price);
        free_str_ptr!(self.nonce);
        free_str_ptr!(self.input);
    }
}

impl Free for DisplayETH {
    unsafe fn free(&self) {
        let x = Box::from_raw(self.overview);
        x.free();
        free_str_ptr!(self.tx_type);
        let y = Box::from_raw(self.detail);
        y.free()
    }
}

impl From<ParsedEthereumTransaction> for DisplayETH {
    fn from(value: ParsedEthereumTransaction) -> Self {
        Self {
            tx_type: match value.max_priority_fee_per_gas {
                Some(_) => convert_c_char(String::from("FeeMarket")),
                None => convert_c_char(String::from("Legacy")),
            },
            chain_id: value.chain_id,
            replay_protected: value.replay_protected,
            overview: DisplayETHOverview::from(value.clone()).c_ptr(),
            detail: DisplayETHDetail::from(value.clone()).c_ptr(),
        }
    }
}

impl From<ParsedEthereumTransaction> for DisplayETHOverview {
    fn from(tx: ParsedEthereumTransaction) -> Self {
        Self {
            value: convert_c_char(tx.value),
            max_txn_fee: convert_c_char(tx.max_txn_fee),
            gas_price: match tx.gas_price {
                None => null_mut(),
                Some(s) => convert_c_char(s),
            },
            gas_limit: convert_c_char(tx.gas_limit),
            from: tx.from.map(convert_c_char).unwrap_or(null_mut()),
            to: convert_c_char(tx.to),
        }
    }
}
// parse evm transaction detail
impl From<ParsedEthereumTransaction> for DisplayETHDetail {
    fn from(tx: ParsedEthereumTransaction) -> Self {
        Self {
            value: convert_c_char(tx.value),
            max_txn_fee: convert_c_char(tx.max_txn_fee),
            max_fee: tx.max_fee.map(convert_c_char).unwrap_or(null_mut()),
            max_priority: tx.max_priority.map(convert_c_char).unwrap_or(null_mut()),
            max_fee_price: tx.max_fee_per_gas.map(convert_c_char).unwrap_or(null_mut()),
            max_priority_price: tx
                .max_priority_fee_per_gas
                .map(convert_c_char)
                .unwrap_or(null_mut()),
            gas_price: tx.gas_price.map(convert_c_char).unwrap_or(null_mut()),
            gas_limit: convert_c_char(tx.gas_limit),
            from: tx.from.map(convert_c_char).unwrap_or(null_mut()),
            to: convert_c_char(tx.to),
            nonce: convert_c_char(tx.nonce),
            input: convert_c_char(tx.input),
        }
    }
}

#[repr(C)]
pub struct DisplayETHPersonalMessage {
    raw_message: PtrString,
    utf8_message: PtrString,
    from: PtrString,
}

impl From<PersonalMessage> for DisplayETHPersonalMessage {
    fn from(message: PersonalMessage) -> Self {
        Self {
            raw_message: convert_c_char(message.raw_message),
            utf8_message: if message.utf8_message.is_empty() {
                null_mut()
            } else {
                convert_c_char(message.utf8_message)
            },
            from: message.from.map(convert_c_char).unwrap_or(null_mut()),
        }
    }
}

impl_c_ptr!(DisplayETHPersonalMessage);

impl Free for DisplayETHPersonalMessage {
    unsafe fn free(&self) {
        free_str_ptr!(self.raw_message);
        free_str_ptr!(self.utf8_message);
        free_str_ptr!(self.from);
    }
}

#[repr(C)]
pub struct DisplayETHTypedData {
    name: PtrString,
    version: PtrString,
    chain_id: PtrString,
    verifying_contract: PtrString,
    salt: PtrString,
    primary_type: PtrString,
    message: PtrString,
    from: PtrString,
    domain_hash: PtrString,
    message_hash: PtrString,
    safe_tx_hash: PtrString,
}

impl TryFrom<TypedData> for DisplayETHTypedData {
    type Error = RustCError;

    fn try_from(message: TypedData) -> Result<Self, Self::Error> {
        fn to_ptr_string(string: String) -> Result<PtrString, RustCError> {
            if string.is_empty() {
                Ok(null_mut())
            } else {
                try_convert_c_char(string)
            }
        }

        fn optional_field(value: Option<String>) -> Result<PtrString, RustCError> {
            Ok(value
                .map(try_convert_c_char)
                .transpose()?
                .unwrap_or(null_mut()))
        }

        for value in [
            &message.name,
            &message.version,
            &message.chain_id,
            &message.verifying_contract,
            &message.salt,
        ]
        .into_iter()
        .flatten()
        {
            validate_c_char(value)?;
        }
        validate_c_char(&message.primary_type)?;
        validate_c_char(&message.message)?;
        if let Some(from) = message.from.as_deref() {
            validate_c_char(from)?;
        }
        validate_c_char(&message.domain_separator)?;
        validate_c_char(&message.message_hash)?;
        validate_c_char(&message.safe_tx_hash)?;

        Ok(Self {
            name: optional_field(message.name)?,
            version: optional_field(message.version)?,
            chain_id: optional_field(message.chain_id)?,
            verifying_contract: optional_field(message.verifying_contract)?,
            salt: optional_field(message.salt)?,
            primary_type: to_ptr_string(message.primary_type)?,
            message: to_ptr_string(message.message)?,
            from: match message.from {
                Some(from) => to_ptr_string(from)?,
                None => null_mut(),
            },
            domain_hash: to_ptr_string(message.domain_separator)?,
            message_hash: to_ptr_string(message.message_hash)?,
            safe_tx_hash: to_ptr_string(message.safe_tx_hash)?,
        })
    }
}

impl_c_ptr!(DisplayETHTypedData);

impl Free for DisplayETHTypedData {
    unsafe fn free(&self) {
        free_str_ptr!(self.name);
        free_str_ptr!(self.version);
        free_str_ptr!(self.chain_id);
        free_str_ptr!(self.verifying_contract);
        free_str_ptr!(self.salt);
        free_str_ptr!(self.primary_type);
        free_str_ptr!(self.message);
        free_str_ptr!(self.from);
        free_str_ptr!(self.domain_hash);
        free_str_ptr!(self.message_hash);
        free_str_ptr!(self.safe_tx_hash);
    }
}

pub enum TransactionType {
    Legacy,
    TypedTransaction,
    PersonalMessage,
    TypedData,
}

impl From<DataType> for TransactionType {
    fn from(value: DataType) -> Self {
        match value {
            DataType::Transaction => TransactionType::Legacy,
            DataType::TypedTransaction => TransactionType::TypedTransaction,
            DataType::TypedData => TransactionType::TypedData,
            DataType::PersonalMessage => TransactionType::PersonalMessage,
        }
    }
}

#[repr(C)]
pub struct DisplayContractData {
    pub contract_name: PtrString,
    pub method_name: PtrString,
    pub params: PtrT<VecFFI<DisplayContractParam>>,
}

impl_c_ptr!(DisplayContractData);

impl From<ContractData> for DisplayContractData {
    fn from(value: ContractData) -> Self {
        Self {
            contract_name: convert_c_char(value.get_contract_name()),
            method_name: convert_c_char(value.get_method_name()),
            params: VecFFI::from(
                value
                    .get_params()
                    .iter()
                    .map(DisplayContractParam::from)
                    .collect_vec(),
            )
            .c_ptr(),
        }
    }
}

impl Free for DisplayContractData {
    unsafe fn free(&self) {
        free_str_ptr!(self.method_name);
        free_str_ptr!(self.contract_name);
        let x = Box::from_raw(self.params);
        let v = Vec::from_raw_parts(x.data, x.size, x.cap);
        for x in v {
            x.free()
        }
    }
}

#[repr(C)]
pub struct DisplayContractParam {
    pub name: PtrString,
    pub value: PtrString,
    pub param_type: PtrString,
}

impl From<&ContractMethodParam> for DisplayContractParam {
    fn from(value: &ContractMethodParam) -> Self {
        Self {
            name: convert_c_char(value.get_name()),
            value: convert_c_char(value.get_value()),
            param_type: convert_c_char(value.get_param_type()),
        }
    }
}

impl Free for DisplayContractParam {
    unsafe fn free(&self) {
        free_str_ptr!(self.name);
        free_str_ptr!(self.value);
    }
}

impl_c_ptr!(DisplayContractParam);

#[repr(C)]
pub struct EthParsedErc20Transaction {
    pub to: PtrString,
    pub value: PtrString,
}

impl From<app_ethereum::erc20::ParsedErc20Transaction> for EthParsedErc20Transaction {
    fn from(value: app_ethereum::erc20::ParsedErc20Transaction) -> Self {
        Self {
            to: convert_c_char(value.to),
            value: convert_c_char(value.value),
        }
    }
}

impl Free for EthParsedErc20Transaction {
    unsafe fn free(&self) {
        free_str_ptr!(self.to);
        free_str_ptr!(self.value);
    }
}

impl_c_ptr!(EthParsedErc20Transaction);

#[repr(C)]
pub struct EthParsedErc20Approval {
    pub spender: PtrString,
    pub value: PtrString,
}

impl_c_ptr!(EthParsedErc20Approval);

impl From<app_ethereum::erc20::ParsedErc20Approval> for EthParsedErc20Approval {
    fn from(value: app_ethereum::erc20::ParsedErc20Approval) -> Self {
        Self {
            spender: convert_c_char(value.spender),
            value: convert_c_char(value.value),
        }
    }
}

impl Free for EthParsedErc20Approval {
    unsafe fn free(&self) {
        free_str_ptr!(self.spender);
        free_str_ptr!(self.value);
    }
}

#[repr(C)]
pub struct DisplayETHBatchTx {
    pub txs: PtrT<VecFFI<DisplayETH>>,
}

impl From<Vec<DisplayETH>> for DisplayETHBatchTx {
    fn from(value: Vec<DisplayETH>) -> Self {
        Self {
            txs: VecFFI::from(value).c_ptr(),
        }
    }
}

impl Free for DisplayETHBatchTx {
    unsafe fn free(&self) {
        free_vec!(self.txs);
    }
}

#[repr(C)]
pub struct DisplaySwapkitContractData {
    pub vault: PtrString,
    pub swap_in_asset: PtrString,
    pub swap_in_amount: PtrString,
    pub swap_out_asset: PtrString,
    pub swap_out_asset_contract_address: PtrString,
    pub receive_address: PtrString,
    pub expiration: PtrString,
}

impl From<app_ethereum::swap::SwapkitContractData> for DisplaySwapkitContractData {
    fn from(value: app_ethereum::swap::SwapkitContractData) -> Self {
        Self {
            vault: convert_c_char(value.vault),
            swap_in_asset: convert_c_char(value.swap_in_asset),
            swap_in_amount: convert_c_char(value.swap_in_amount),
            swap_out_asset: convert_c_char(value.swap_out_asset),
            swap_out_asset_contract_address: value
                .swap_out_asset_contract_address
                .map(convert_c_char)
                .unwrap_or(null_mut()),
            receive_address: convert_c_char(value.receive_address),
            expiration: value.expiration.map(convert_c_char).unwrap_or(null_mut()),
        }
    }
}

impl_c_ptr!(DisplaySwapkitContractData);

impl Free for DisplaySwapkitContractData {
    unsafe fn free(&self) {
        free_str_ptr!(self.vault);
        free_str_ptr!(self.swap_in_asset);
        free_str_ptr!(self.swap_in_amount);
        free_str_ptr!(self.swap_out_asset);
        free_str_ptr!(self.receive_address);
        free_str_ptr!(self.expiration);
    }
}

impl_c_ptr!(DisplayETHBatchTx);

make_free_method!(TransactionParseResult<DisplayETH>);
make_free_method!(TransactionParseResult<DisplayETHPersonalMessage>);
make_free_method!(TransactionParseResult<DisplayETHTypedData>);
make_free_method!(TransactionParseResult<DisplayETHBatchTx>);
make_free_method!(Response<DisplayContractData>);
make_free_method!(TransactionParseResult<EthParsedErc20Transaction>);
make_free_method!(Response<EthParsedErc20Approval>);
make_free_method!(Response<DisplaySwapkitContractData>);
