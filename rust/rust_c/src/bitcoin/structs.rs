use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ptr::null_mut;

use crate::common::ffi::VecFFI;
use crate::common::free::Free;
use crate::common::structs::Response;
use crate::common::structs::TransactionParseResult;
use crate::common::types::{PtrString, PtrT};
use crate::common::ur::UREncodeResult;
use crate::common::utils::convert_c_char;
use crate::{free_str_ptr, impl_c_ptr, make_free_method};
use app_bitcoin;
use app_bitcoin::parsed_tx::{DetailTx, OverviewTx, ParsedInput, ParsedOutput, ParsedTx};

#[repr(C)]
pub struct PsbtSignResult {
    base_str: PtrString,
    hex_str: PtrString,
    ur_result: PtrT<UREncodeResult>,
}

impl PsbtSignResult {
    pub fn new(psbt_bytes: &Vec<u8>, ur_result: PtrT<UREncodeResult>) -> Self {
        PsbtSignResult {
            base_str: convert_c_char(base64::encode(psbt_bytes)),
            hex_str: convert_c_char(hex::encode(psbt_bytes)),
            ur_result,
        }
    }
}

impl Free for PsbtSignResult {
    unsafe fn free(&self) {
        free_str_ptr!(self.base_str);
        free_str_ptr!(self.hex_str);
        let x = Box::from_raw(self.ur_result);
        x.free();
    }
}

impl_c_ptr!(PsbtSignResult);

make_free_method!(Response<PsbtSignResult>);

pub(super) struct BitcoinPsbtReview(pub(super) app_bitcoin::PsbtReview);

#[repr(C)]
pub struct DisplayTx {
    overview: *mut DisplayTxOverview,
    detail: *mut DisplayTxDetail,
    pub(super) review: *mut BitcoinPsbtReview,
}

#[repr(C)]
pub struct DisplayTxOverview {
    total_output_amount: PtrString,
    fee_amount: PtrString,
    total_output_sat: PtrString,
    fee_sat: PtrString,
    from: PtrT<VecFFI<DisplayTxOverviewInput>>,
    to: PtrT<VecFFI<DisplayTxOverviewOutput>>,
    network: PtrString,
    is_multisig: bool,
    fee_larger_than_amount: bool,
    is_large_fee: bool,
    sign_status: PtrString,
    need_sign: bool,
    has_witness_only_inputs: bool,
    fee_is_lower_bound: bool,
    fee_is_unknown: bool,
    sighash_type: PtrString,
    is_sighash_single: bool,
    is_sighash_none: bool,
}

impl_c_ptr!(DisplayTxOverview);

#[repr(C)]
pub struct DisplayTxDetail {
    total_input_amount: PtrString,
    total_output_amount: PtrString,
    fee_amount: PtrString,
    from: PtrT<VecFFI<DisplayTxDetailInput>>,
    to: PtrT<VecFFI<DisplayTxDetailOutput>>,
    network: PtrString,
    total_input_sat: PtrString,
    total_output_sat: PtrString,
    fee_sat: PtrString,
    fee_is_lower_bound: bool,
    fee_is_unknown: bool,
    sign_status: PtrString,
}

impl_c_ptr!(DisplayTxDetail);

#[repr(C)]
pub struct DisplayTxOverviewInput {
    address: PtrString,
}

#[repr(C)]
pub struct DisplayTxDetailInput {
    has_address: bool,
    address: PtrString,
    amount: PtrString,
    token: PtrString,
    input_txid: PtrString,
    input_vout: u32,
    is_mine: bool,
    path: PtrString,
    is_external: bool,
    need_sign: bool,
    wallet_signed: bool,
    has_required_signatures: bool,
}

#[repr(C)]
pub struct DisplayTxOverviewOutput {
    address: PtrString,
    token: PtrString,
    is_mine: bool,
    is_external: bool,
}

#[repr(C)]
pub struct DisplayTxDetailOutput {
    address: PtrString,
    amount: PtrString,
    token: PtrString,
    is_mine: bool,
    path: PtrString,
    is_external: bool,
}

impl From<ParsedTx> for DisplayTx {
    fn from(value: ParsedTx) -> Self {
        DisplayTx {
            overview: DisplayTxOverview::from(value.overview).c_ptr(),
            detail: DisplayTxDetail::from(value.detail).c_ptr(),
            review: null_mut(),
        }
    }
}

impl From<OverviewTx> for DisplayTxOverview {
    fn from(value: OverviewTx) -> Self {
        DisplayTxOverview {
            total_output_amount: convert_c_char(value.total_output_amount),
            fee_amount: convert_c_char(value.fee_amount),
            fee_larger_than_amount: value.fee_larger_than_amount,
            is_large_fee: value.is_large_fee,
            total_output_sat: convert_c_char(value.total_output_sat),
            fee_sat: convert_c_char(value.fee_sat),
            from: VecFFI::from(
                value
                    .from
                    .iter()
                    .map(|v| DisplayTxOverviewInput {
                        address: convert_c_char(v.clone()),
                    })
                    .collect::<Vec<DisplayTxOverviewInput>>(),
            )
            .c_ptr(),
            to: VecFFI::from(
                value
                    .to
                    .iter()
                    .map(|v| DisplayTxOverviewOutput {
                        address: convert_c_char(v.address.clone()),
                        token: v.token.clone().map(convert_c_char).unwrap_or(null_mut()),
                        is_external: v.is_external,
                        is_mine: v.is_mine,
                    })
                    .collect::<Vec<DisplayTxOverviewOutput>>(),
            )
            .c_ptr(),
            network: convert_c_char(value.network),
            is_multisig: value.is_multisig,
            sign_status: if let Some(sign_status) = value.sign_status {
                convert_c_char(sign_status)
            } else {
                null_mut()
            },
            need_sign: value.need_sign,
            has_witness_only_inputs: value.has_witness_only_inputs,
            fee_is_lower_bound: value.fee_is_lower_bound,
            fee_is_unknown: value.fee_is_unknown,
            sighash_type: value.sighash_type.map(convert_c_char).unwrap_or(null_mut()),
            is_sighash_single: value.is_sighash_single,
            is_sighash_none: value.is_sighash_none,
        }
    }
}

impl From<DetailTx> for DisplayTxDetail {
    fn from(value: DetailTx) -> Self {
        DisplayTxDetail {
            total_input_amount: convert_c_char(value.total_input_amount),
            total_output_amount: convert_c_char(value.total_output_amount),
            fee_amount: convert_c_char(value.fee_amount),
            from: VecFFI::from(
                value
                    .from
                    .iter()
                    .map(|v| DisplayTxDetailInput::from(v.clone()))
                    .collect::<Vec<DisplayTxDetailInput>>(),
            )
            .c_ptr(),
            to: VecFFI::from(
                value
                    .to
                    .iter()
                    .map(|v| DisplayTxDetailOutput::from(v.clone()))
                    .collect::<Vec<DisplayTxDetailOutput>>(),
            )
            .c_ptr(),
            network: convert_c_char(value.network),
            total_output_sat: convert_c_char(value.total_output_sat),
            total_input_sat: convert_c_char(value.total_input_sat),
            fee_sat: convert_c_char(value.fee_sat),
            fee_is_lower_bound: value.fee_is_lower_bound,
            fee_is_unknown: value.fee_is_unknown,
            sign_status: if let Some(sign_status) = value.sign_status {
                convert_c_char(sign_status)
            } else {
                null_mut()
            },
        }
    }
}

impl From<ParsedInput> for DisplayTxDetailInput {
    fn from(value: ParsedInput) -> Self {
        DisplayTxDetailInput {
            has_address: value.address.is_some(),
            address: value.address.map(convert_c_char).unwrap_or(null_mut()),
            amount: convert_c_char(value.amount),
            token: value.token.map(convert_c_char).unwrap_or(null_mut()),
            input_txid: convert_c_char(value.input_txid),
            input_vout: value.input_vout,
            is_mine: value.path.is_some(),
            path: value.path.map(convert_c_char).unwrap_or(null_mut()),
            is_external: value.is_external,
            need_sign: value.need_sign,
            wallet_signed: value.wallet_signed,
            has_required_signatures: value.has_required_signatures,
        }
    }
}

impl From<ParsedOutput> for DisplayTxDetailOutput {
    fn from(value: ParsedOutput) -> Self {
        DisplayTxDetailOutput {
            address: convert_c_char(value.address),
            amount: convert_c_char(value.amount),
            token: value.token.map(convert_c_char).unwrap_or(null_mut()),
            is_mine: value.is_mine,
            path: value.path.map(convert_c_char).unwrap_or(null_mut()),
            is_external: value.is_external,
        }
    }
}

impl Free for DisplayTx {
    unsafe fn free(&self) {
        if !self.review.is_null() {
            drop(Box::from_raw(self.review));
        }
        let x = Box::from_raw(self.overview);
        let y = Box::from_raw(self.detail);
        x.free();
        y.free();
    }
}

make_free_method!(TransactionParseResult<DisplayTx>);

impl Free for DisplayTxOverview {
    unsafe fn free(&self) {
        let x = Box::from_raw(self.from);
        let ve = Vec::from_raw_parts(x.data, x.size, x.cap);
        ve.iter().for_each(|v| {
            v.free();
        });
        let x = Box::from_raw(self.to);
        let ve = Vec::from_raw_parts(x.data, x.size, x.cap);
        ve.iter().for_each(|v| {
            v.free();
        });

        let _ = Box::from_raw(self.total_output_amount);
        let _ = Box::from_raw(self.fee_amount);
        let _ = Box::from_raw(self.total_output_sat);
        let _ = Box::from_raw(self.fee_sat);
        let _ = Box::from_raw(self.network);
    }
}

impl Free for DisplayTxDetail {
    unsafe fn free(&self) {
        let x = Box::from_raw(self.from);
        let ve = Vec::from_raw_parts(x.data, x.size, x.cap);
        ve.iter().for_each(|v| {
            v.free();
        });
        let x = Box::from_raw(self.to);
        let ve = Vec::from_raw_parts(x.data, x.size, x.cap);
        ve.iter().for_each(|v| {
            v.free();
        });

        let _ = Box::from_raw(self.total_input_amount);
        let _ = Box::from_raw(self.total_output_amount);
        let _ = Box::from_raw(self.fee_amount);
        let _ = Box::from_raw(self.network);
        let _ = Box::from_raw(self.total_input_sat);
        let _ = Box::from_raw(self.total_output_sat);
        let _ = Box::from_raw(self.fee_sat);
    }
}

impl Free for DisplayTxOverviewInput {
    unsafe fn free(&self) {
        let _ = Box::from_raw(self.address);
    }
}

impl Free for DisplayTxDetailInput {
    unsafe fn free(&self) {
        free_str_ptr!(self.token);
        let _ = Box::from_raw(self.address);
        let _ = Box::from_raw(self.amount);
        let _ = Box::from_raw(self.input_txid);
        let _ = Box::from_raw(self.path);
    }
}

impl Free for DisplayTxOverviewOutput {
    unsafe fn free(&self) {
        free_str_ptr!(self.token);
        let _ = Box::from_raw(self.address);
    }
}

impl Free for DisplayTxDetailOutput {
    unsafe fn free(&self) {
        free_str_ptr!(self.token);
        let _ = Box::from_raw(self.address);
        let _ = Box::from_raw(self.amount);
        let _ = Box::from_raw(self.path);
    }
}

#[repr(C)]
pub struct DisplayBtcMsg {
    pub detail: PtrString,
    pub address: PtrString,
}

impl_c_ptr!(DisplayBtcMsg);

impl Free for DisplayBtcMsg {
    unsafe fn free(&self) {
        free_str_ptr!(self.detail);
        free_str_ptr!(self.address);
    }
}

make_free_method!(TransactionParseResult<DisplayBtcMsg>);
