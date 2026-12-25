use crate::common::ffi::VecFFI;
use crate::common::free::{free_ptr_string, Free};
use crate::common::structs::TransactionParseResult;
use crate::common::types::{PtrString, PtrT};
use crate::common::utils::convert_c_char;
use crate::{check_and_free_ptr, free_str_ptr, impl_c_ptr, impl_c_ptrs, make_free_method};
use alloc::boxed::Box;
use alloc::string::ToString;
use alloc::vec::Vec;
use app_near::parser::overview::NearTxOverview;
use app_near::parser::structs::{NearTxDisplayType, ParsedNearTx};
use core::ptr::null_mut;
use itertools::Itertools;

#[repr(C)]
pub struct DisplayNearTx {
    pub network: PtrString,
    pub overview: PtrT<DisplayNearTxOverview>,
    pub detail: PtrString,
    pub signer: PtrString,
    pub receiver: PtrString,
    pub action_type: PtrString,
    pub amount: PtrString,
    pub gas: PtrString,
    pub deposit: PtrString,
    pub method: PtrString,
    pub raw_hash: PtrString,
    pub is_fallback: bool,
}

#[repr(C)]
pub struct DisplayNearTxOverviewGeneralAction {
    pub action: PtrString,
}

impl Free for DisplayNearTxOverviewGeneralAction {
    unsafe fn free(&self) {
        free_str_ptr!(self.action)
    }
}

#[repr(C)]
pub struct DisplayNearTxOverview {
    // `Transfer`, `General`
    pub display_type: PtrString,
    // 'Transfer',
    pub main_action: PtrString,
    // transfer
    pub transfer_value: PtrString,
    pub transfer_from: PtrString,
    pub transfer_to: PtrString,
    // general
    pub action_list: PtrT<VecFFI<DisplayNearTxOverviewGeneralAction>>,
}

impl_c_ptrs!(DisplayNearTx, DisplayNearTxOverview);

impl Default for DisplayNearTxOverview {
    fn default() -> Self {
        Self {
            display_type: null_mut(),
            transfer_value: null_mut(),
            main_action: null_mut(),
            transfer_from: null_mut(),
            transfer_to: null_mut(),
            action_list: null_mut(),
        }
    }
}

fn optional_c_char(value: &Option<alloc::string::String>) -> PtrString {
    match value {
        Some(text) if !text.is_empty() => convert_c_char(text.to_string()),
        _ => null_mut(),
    }
}

impl Free for DisplayNearTx {
    unsafe fn free(&self) {
        check_and_free_ptr!(self.overview);
        free_str_ptr!(self.network);
        free_str_ptr!(self.detail);
        free_str_ptr!(self.signer);
        free_str_ptr!(self.receiver);
        free_str_ptr!(self.action_type);
        free_str_ptr!(self.amount);
        free_str_ptr!(self.gas);
        free_str_ptr!(self.deposit);
        free_str_ptr!(self.method);
        free_str_ptr!(self.raw_hash);
    }
}

impl Free for DisplayNearTxOverview {
    unsafe fn free(&self) {
        free_str_ptr!(self.display_type);
        free_str_ptr!(self.main_action);
        free_str_ptr!(self.transfer_value);
        free_str_ptr!(self.transfer_from);
        free_str_ptr!(self.transfer_to);
        if !self.action_list.is_null() {
            let x = Box::from_raw(self.action_list);
            let ve = Vec::from_raw_parts(x.data, x.size, x.cap);
            ve.iter().for_each(|v| {
                v.free();
            });
        }
    }
}

impl From<ParsedNearTx> for DisplayNearTx {
    fn from(value: ParsedNearTx) -> Self {
        DisplayNearTx {
            network: convert_c_char(value.network.to_string()),
            overview: DisplayNearTxOverview::from(&value).c_ptr(),
            detail: convert_c_char(value.detail.clone()),
            signer: convert_c_char(value.review.signer.clone()),
            receiver: convert_c_char(value.review.receiver.clone()),
            action_type: convert_c_char(value.review.action_type.clone()),
            amount: optional_c_char(&value.review.amount),
            gas: optional_c_char(&value.review.gas),
            deposit: optional_c_char(&value.review.deposit),
            method: optional_c_char(&value.review.method),
            raw_hash: optional_c_char(&value.review.raw_hash),
            is_fallback: matches!(value.display_type, NearTxDisplayType::HashFallback),
        }
    }
}

impl From<&ParsedNearTx> for DisplayNearTxOverview {
    fn from(value: &ParsedNearTx) -> Self {
        let display_type = convert_c_char(value.display_type.to_string());
        match value.display_type {
            NearTxDisplayType::Transfer => {
                if let NearTxOverview::Transfer(overview) = &value.overview {
                    return Self {
                        display_type,
                        //transfer
                        transfer_value: convert_c_char(overview.value.to_string()),
                        main_action: convert_c_char(overview.main_action.to_string()),
                        transfer_from: convert_c_char(overview.from.to_string()),
                        transfer_to: convert_c_char(overview.to.to_string()),
                        ..DisplayNearTxOverview::default()
                    };
                }
            }
            NearTxDisplayType::General => {
                if let NearTxOverview::General(overview) = &value.overview {
                    return Self {
                        display_type,
                        //vote
                        action_list: VecFFI::from(
                            overview
                                .action_list
                                .iter()
                                .map(|v| DisplayNearTxOverviewGeneralAction {
                                    action: convert_c_char(v.to_string()),
                                })
                                .collect_vec(),
                        )
                        .c_ptr(),
                        ..DisplayNearTxOverview::default()
                    };
                }
            }
            NearTxDisplayType::HashFallback => {
                return Self {
                    display_type,
                    ..DisplayNearTxOverview::default()
                };
            }
        }
        DisplayNearTxOverview::default()
    }
}

make_free_method!(TransactionParseResult<DisplayNearTx>);
