#![cfg(target_os = "macos")]

use core_foundation::{array::CFArray, base::TCFType, string::CFString};
use core_foundation_sys::{
    array::CFArrayRef,
    base::{CFRelease, CFTypeRef, OSStatus},
    string::CFStringRef,
};
use security_framework_sys::{
    base::{
        SecAccessRef, SecKeychainAttribute, SecKeychainAttributeList, SecKeychainItemRef,
        errSecItemNotFound, errSecSuccess,
    },
    keychain::SecKeychainFindGenericPassword,
    keychain_item::{
        SecKeychainItemDelete, SecKeychainItemFreeContent, SecKeychainItemModifyAttributesAndData,
    },
};
use std::{
    ffi::CString,
    os::raw::{c_char, c_void},
    path::Path,
    ptr,
};
use thiserror::Error;
use zeroize::Zeroizing;

const GENERIC_PASSWORD_CLASS: u32 = u32::from_be_bytes(*b"genp");
const ACCOUNT_ATTRIBUTE: u32 = u32::from_be_bytes(*b"acct");
const SERVICE_ATTRIBUTE: u32 = u32::from_be_bytes(*b"svce");

enum OpaqueSecTrustedApplicationRef {}
type SecTrustedApplicationRef = *mut OpaqueSecTrustedApplicationRef;

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn SecTrustedApplicationCreateFromPath(
        path: *const c_char,
        app: *mut SecTrustedApplicationRef,
    ) -> OSStatus;
    fn SecAccessCreate(
        descriptor: CFStringRef,
        trusted_list: CFArrayRef,
        access_ref: *mut SecAccessRef,
    ) -> OSStatus;
    fn SecKeychainItemCreateFromContent(
        item_class: u32,
        attributes: *mut SecKeychainAttributeList,
        length: u32,
        data: *const c_void,
        keychain: *mut c_void,
        initial_access: SecAccessRef,
        item_ref: *mut SecKeychainItemRef,
    ) -> OSStatus;
    fn SecKeychainItemSetAccess(item_ref: SecKeychainItemRef, access: SecAccessRef) -> OSStatus;
}

#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
pub enum MacKeychainError {
    #[error("keychain item not found")]
    NotFound,
    #[error("keychain operation unavailable")]
    Unavailable,
}

struct OwnedCf(CFTypeRef);

impl Drop for OwnedCf {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: every value stored here follows Core Foundation's create rule.
            unsafe { CFRelease(self.0) };
        }
    }
}

struct OwnedKeychainItem(SecKeychainItemRef);

impl OwnedKeychainItem {
    fn new(reference: SecKeychainItemRef) -> Self {
        Self(reference)
    }

    fn is_null(&self) -> bool {
        self.0.is_null()
    }

    fn as_ptr(&self) -> SecKeychainItemRef {
        self.0
    }
}

impl Drop for OwnedKeychainItem {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: SecKeychainFindGenericPassword and SecKeychainItemCreateFromContent return
            // create-rule references that must be released exactly once.
            unsafe { CFRelease(self.0.cast()) };
            self.0 = ptr::null_mut();
        }
    }
}

struct OwnedKeychainContent(*mut c_void);

impl Drop for OwnedKeychainContent {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: this buffer was allocated by SecKeychainFindGenericPassword and has not
            // previously been released. FreeContent is the required matching release operation.
            let _ = unsafe { SecKeychainItemFreeContent(ptr::null_mut(), self.0) };
            self.0 = ptr::null_mut();
        }
    }
}

fn status(value: OSStatus) -> Result<(), MacKeychainError> {
    if value == errSecSuccess {
        Ok(())
    } else if value == errSecItemNotFound {
        Err(MacKeychainError::NotFound)
    } else {
        Err(MacKeychainError::Unavailable)
    }
}

fn checked_len(value: &[u8]) -> Result<u32, MacKeychainError> {
    checked_len_usize(value.len())
}

fn checked_len_usize(length: usize) -> Result<u32, MacKeychainError> {
    length.try_into().map_err(|_| MacKeychainError::Unavailable)
}

fn trusted_application(path: Option<&Path>) -> Result<OwnedCf, MacKeychainError> {
    let path = path
        .map(|path| CString::new(path.as_os_str().as_encoded_bytes()))
        .transpose()
        .map_err(|_| MacKeychainError::Unavailable)?;
    let mut reference = ptr::null_mut();
    // SAFETY: the output pointer is valid and the optional C string remains alive for the call.
    let result = unsafe {
        SecTrustedApplicationCreateFromPath(
            path.as_ref().map_or(ptr::null(), |path| path.as_ptr()),
            &mut reference,
        )
    };
    let reference = OwnedCf(reference.cast());
    status(result)?;
    if reference.0.is_null() {
        return Err(MacKeychainError::Unavailable);
    }
    Ok(reference)
}

fn access_for(helper: &Path) -> Result<OwnedCf, MacKeychainError> {
    let current = trusted_application(None)?;
    let helper = trusted_application(Some(helper))?;
    let trusted = CFArray::from_copyable(&[current.0, helper.0]);
    let descriptor = CFString::new("codexhero DeepSeek API Key");
    let mut access = ptr::null_mut();
    // SAFETY: descriptor and trusted array are valid CF objects for the duration of the call.
    let result = unsafe {
        SecAccessCreate(
            descriptor.as_concrete_TypeRef(),
            trusted.as_concrete_TypeRef(),
            &mut access,
        )
    };
    let access = OwnedCf(access.cast());
    status(result)?;
    if access.0.is_null() {
        return Err(MacKeychainError::Unavailable);
    }
    Ok(access)
}

fn find_item(
    service: &[u8],
    service_length: u32,
    account: &[u8],
    account_length: u32,
) -> Result<(Zeroizing<Vec<u8>>, OwnedKeychainItem), MacKeychainError> {
    let mut credential_length = 0_u32;
    let mut credential_data = ptr::null_mut();
    let mut item = ptr::null_mut();
    // SAFETY: all input slices remain alive and output pointers are valid for the call.
    let result = unsafe {
        SecKeychainFindGenericPassword(
            ptr::null(),
            service_length,
            service.as_ptr().cast(),
            account_length,
            account.as_ptr().cast(),
            &mut credential_length,
            &mut credential_data,
            &mut item,
        )
    };
    // Adopt every create-rule output before inspecting status, so even a defensive failure path
    // cannot leak a partially returned item or content allocation.
    let item = OwnedKeychainItem::new(item);
    let content = OwnedKeychainContent(credential_data);
    status(result)?;
    if item.is_null() {
        return Err(MacKeychainError::Unavailable);
    }
    if credential_length > 0 && credential_data.is_null() {
        return Err(MacKeychainError::Unavailable);
    }
    let mut credential = Zeroizing::new(Vec::with_capacity(credential_length as usize));
    if credential_length > 0 {
        // SAFETY: Security.framework returned `credential_length` initialized bytes. The owned
        // content guard remains alive until after the bytes have been copied into Zeroizing.
        let source = unsafe {
            std::slice::from_raw_parts(content.0.cast::<u8>(), credential_length as usize)
        };
        credential.extend_from_slice(source);
    }
    Ok((credential, item))
}

pub fn get(service: &str, account: &str) -> Result<Zeroizing<Vec<u8>>, MacKeychainError> {
    let service = service.as_bytes();
    let account = account.as_bytes();
    let service_length = checked_len(service)?;
    let account_length = checked_len(account)?;
    let (credential, _item) = find_item(service, service_length, account, account_length)?;
    Ok(credential)
}

pub fn put(
    service: &str,
    account: &str,
    credential: &[u8],
    trusted_helper: &Path,
) -> Result<(), MacKeychainError> {
    let service = service.as_bytes();
    let account = account.as_bytes();
    // Validate every caller-controlled length before constructing an ACL or mutating an item.
    let service_length = checked_len(service)?;
    let account_length = checked_len(account)?;
    let credential_length = checked_len(credential)?;
    let access = access_for(trusted_helper)?;
    match find_item(service, service_length, account, account_length) {
        Ok((_old, item)) => {
            // Set the helper ACL before replacing the secret. A failed ACL update must leave the
            // previously committed credential intact.
            // SAFETY: both item and access are valid Security.framework objects.
            status(unsafe { SecKeychainItemSetAccess(item.as_ptr(), access.0.cast_mut().cast()) })?;
            // SAFETY: item is valid, credential remains alive, and no attributes are modified.
            status(unsafe {
                SecKeychainItemModifyAttributesAndData(
                    item.as_ptr(),
                    ptr::null(),
                    credential_length,
                    credential.as_ptr().cast(),
                )
            })?;
            Ok(())
        }
        Err(MacKeychainError::NotFound) => create(
            service,
            service_length,
            account,
            account_length,
            credential,
            credential_length,
            access.0.cast_mut().cast(),
        ),
        Err(error) => Err(error),
    }
}

fn create(
    service: &[u8],
    service_length: u32,
    account: &[u8],
    account_length: u32,
    credential: &[u8],
    credential_length: u32,
    access: SecAccessRef,
) -> Result<(), MacKeychainError> {
    let mut attributes = [
        SecKeychainAttribute {
            tag: SERVICE_ATTRIBUTE,
            length: service_length,
            data: service.as_ptr().cast_mut().cast(),
        },
        SecKeychainAttribute {
            tag: ACCOUNT_ATTRIBUTE,
            length: account_length,
            data: account.as_ptr().cast_mut().cast(),
        },
    ];
    let mut list = SecKeychainAttributeList {
        count: attributes.len() as u32,
        attr: attributes.as_mut_ptr(),
    };
    let mut item = ptr::null_mut();
    // SAFETY: attribute and credential buffers remain alive; access is a valid create-rule object.
    let result = unsafe {
        SecKeychainItemCreateFromContent(
            GENERIC_PASSWORD_CLASS,
            &mut list,
            credential_length,
            credential.as_ptr().cast(),
            ptr::null_mut(),
            access,
            &mut item,
        )
    };
    let item = OwnedKeychainItem::new(item);
    status(result)?;
    if item.is_null() {
        return Err(MacKeychainError::Unavailable);
    }
    Ok(())
}

pub fn delete(service: &str, account: &str) -> Result<(), MacKeychainError> {
    let service = service.as_bytes();
    let account = account.as_bytes();
    let service_length = checked_len(service)?;
    let account_length = checked_len(account)?;
    match find_item(service, service_length, account, account_length) {
        Ok((_credential, item)) => {
            // SAFETY: item is a valid keychain item reference.
            status(unsafe { SecKeychainItemDelete(item.as_ptr()) })
        }
        Err(MacKeychainError::NotFound) => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_validation_rejects_values_larger_than_security_api_limit() {
        assert_eq!(checked_len_usize(u32::MAX as usize), Ok(u32::MAX));
        assert_eq!(
            checked_len_usize(u32::MAX as usize + 1),
            Err(MacKeychainError::Unavailable)
        );
    }

    #[test]
    fn null_owned_references_are_safe_to_drop() {
        drop(OwnedCf(ptr::null()));
        drop(OwnedKeychainItem::new(ptr::null_mut()));
        drop(OwnedKeychainContent(ptr::null_mut()));
    }
}
