//! Safe wrapper over the Text Input Sources (TIS) API.

use std::ffi::{c_char, c_void, CStr};
use std::fmt;
use std::ptr::NonNull;

type Boolean = u8;
type CFIndex = isize;
type CFStringEncoding = u32;
type OSStatus = i32;

type CFArrayRef = *const c_void;
type CFBooleanRef = *const c_void;
type CFStringRef = *const c_void;
type CFTypeRef = *const c_void;
type TISInputSourceRef = *const c_void;

const K_CF_STRING_ENCODING_UTF8: CFStringEncoding = 0x0800_0100;

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    static kTISCategoryKeyboardInputSource: CFStringRef;
    static kTISPropertyInputSourceCategory: CFStringRef;
    static kTISPropertyInputSourceID: CFStringRef;
    static kTISPropertyInputSourceIsSelectCapable: CFStringRef;
    static kTISPropertyLocalizedName: CFStringRef;

    fn TISCopyCurrentKeyboardInputSource() -> TISInputSourceRef;
    fn TISCreateInputSourceList(properties: CFTypeRef, includeAllInstalled: Boolean) -> CFArrayRef;
    fn TISGetInputSourceProperty(
        inputSource: TISInputSourceRef,
        propertyKey: CFStringRef,
    ) -> CFTypeRef;
    fn TISSelectInputSource(inputSource: TISInputSourceRef) -> OSStatus;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFArrayGetCount(theArray: CFArrayRef) -> CFIndex;
    fn CFArrayGetValueAtIndex(theArray: CFArrayRef, idx: CFIndex) -> *const c_void;
    fn CFBooleanGetValue(boolean: CFBooleanRef) -> Boolean;
    fn CFEqual(cf1: CFTypeRef, cf2: CFTypeRef) -> Boolean;
    fn CFRelease(cf: CFTypeRef);
    fn CFStringGetCString(
        theString: CFStringRef,
        buffer: *mut c_char,
        bufferSize: CFIndex,
        encoding: CFStringEncoding,
    ) -> Boolean;
    fn CFStringGetCStringPtr(theString: CFStringRef, encoding: CFStringEncoding) -> *const c_char;
    fn CFStringGetLength(theString: CFStringRef) -> CFIndex;
    fn CFStringGetMaximumSizeForEncoding(length: CFIndex, encoding: CFStringEncoding) -> CFIndex;
}

#[derive(Debug, Eq, PartialEq)]
pub struct SourceInfo {
    pub id: String,
    pub name: String,
}

/// Selectable keyboard input sources, in the order TIS reports them.
pub struct SourceList {
    infos: Vec<SourceInfo>,
    refs: Vec<NonNull<c_void>>,
    _array: OwnedCf,
}

impl SourceList {
    pub fn load() -> Result<Self, Error> {
        // SAFETY: a null filter is documented to return every enabled input source; the returned
        // array follows the Create rule and is released by `OwnedCf`.
        let array = unsafe {
            OwnedCf::from_create(
                TISCreateInputSourceList(std::ptr::null(), 0),
                "TISCreateInputSourceList",
            )?
        };

        // SAFETY: `array` is a live CFArray.
        let count = unsafe { CFArrayGetCount(array.as_ptr()) };
        let capacity = usize::try_from(count).map_err(|_| Error::NegativeCount(count))?;

        let mut infos = Vec::with_capacity(capacity);
        let mut refs = Vec::with_capacity(capacity);
        for index in 0..count {
            // SAFETY: `index` is within `0..count`; the element is retained by `array`, which
            // `SourceList` keeps alive for as long as `refs` holds it.
            let raw = unsafe { CFArrayGetValueAtIndex(array.as_ptr(), index) };
            let source =
                NonNull::new(raw.cast_mut()).ok_or(Error::NullResult("CFArrayGetValueAtIndex"))?;

            if !is_selectable_keyboard_source(source)? {
                continue;
            }

            infos.push(source_info(source)?);
            refs.push(source);
        }

        Ok(Self {
            infos,
            refs,
            _array: array,
        })
    }

    pub fn infos(&self) -> &[SourceInfo] {
        &self.infos
    }

    /// Selects the source at `index` in [`Self::infos`].
    ///
    /// # Panics
    ///
    /// Panics if `index` is out of bounds of [`Self::infos`].
    pub fn select(&self, index: usize) -> Result<(), Error> {
        // SAFETY: the ref is retained by `self._array`, which outlives this borrow.
        let status = unsafe { TISSelectInputSource(self.refs[index].as_ptr().cast_const()) };
        if status == 0 {
            Ok(())
        } else {
            Err(Error::OsStatus("TISSelectInputSource", status))
        }
    }
}

pub fn current() -> Result<SourceInfo, Error> {
    // SAFETY: the returned source follows the Copy rule and is released by `OwnedCf`.
    let source = unsafe {
        OwnedCf::from_create(
            TISCopyCurrentKeyboardInputSource(),
            "TISCopyCurrentKeyboardInputSource",
        )?
    };

    source_info(source.ptr)
}

fn source_info(source: NonNull<c_void>) -> Result<SourceInfo, Error> {
    // SAFETY: the property keys are immutable framework constants.
    let (id_key, name_key) = unsafe { (kTISPropertyInputSourceID, kTISPropertyLocalizedName) };

    Ok(SourceInfo {
        id: string_property(source, id_key, "kTISPropertyInputSourceID")?,
        name: string_property(source, name_key, "kTISPropertyLocalizedName")?,
    })
}

fn is_selectable_keyboard_source(source: NonNull<c_void>) -> Result<bool, Error> {
    // SAFETY: the property keys are immutable framework constants.
    let (select_capable_key, category_key, keyboard_category) = unsafe {
        (
            kTISPropertyInputSourceIsSelectCapable,
            kTISPropertyInputSourceCategory,
            kTISCategoryKeyboardInputSource,
        )
    };

    let select_capable = property(
        source,
        select_capable_key,
        "kTISPropertyInputSourceIsSelectCapable",
    )?;
    // SAFETY: `kTISPropertyInputSourceIsSelectCapable` is documented to hold a CFBoolean.
    if unsafe { CFBooleanGetValue(select_capable.as_ptr().cast_const()) } == 0 {
        return Ok(false);
    }

    let category = property(source, category_key, "kTISPropertyInputSourceCategory")?;
    // SAFETY: both arguments are non-null CF objects.
    Ok(unsafe { CFEqual(category.as_ptr().cast_const(), keyboard_category) } != 0)
}

/// Reads `key`, treating null as an error: TIS returns null only for a missing or invalid
/// property, never for a false or empty value.
fn property(
    source: NonNull<c_void>,
    key: CFStringRef,
    property_name: &'static str,
) -> Result<NonNull<c_void>, Error> {
    // SAFETY: `source` is a live input source and `key` a TIS property key; the result follows
    // the Get rule and lives as long as `source`.
    let value = unsafe { TISGetInputSourceProperty(source.as_ptr().cast_const(), key) };
    NonNull::new(value.cast_mut()).ok_or(Error::MissingProperty(property_name))
}

fn string_property(
    source: NonNull<c_void>,
    key: CFStringRef,
    property_name: &'static str,
) -> Result<String, Error> {
    let value = property(source, key, property_name)?;
    cf_string_to_string(value).map_err(|reason| Error::StringProperty {
        property: property_name,
        reason,
    })
}

/// Copies `value` out as UTF-8; `value` must be a live `CFString`.
fn cf_string_to_string(value: NonNull<c_void>) -> Result<String, CfStringError> {
    let value = value.as_ptr().cast_const();
    // SAFETY: `value` is a live CFString; a non-null result is a NUL-terminated buffer owned by it.
    let direct = unsafe { CFStringGetCStringPtr(value, K_CF_STRING_ENCODING_UTF8) };
    if !direct.is_null() {
        // SAFETY: see above.
        return c_str_to_string(unsafe { CStr::from_ptr(direct) });
    }

    // SAFETY: `value` is a live CFString.
    let length = unsafe { CFStringGetLength(value) };
    // SAFETY: pure size computation.
    let max_size = unsafe { CFStringGetMaximumSizeForEncoding(length, K_CF_STRING_ENCODING_UTF8) };
    let buffer_size = max_size
        .checked_add(1)
        .filter(|size| *size > 0)
        .ok_or(CfStringError::SizeOutOfRange(max_size))?;
    let buffer_len =
        usize::try_from(buffer_size).map_err(|_| CfStringError::SizeOutOfRange(max_size))?;
    let mut buffer = vec![0; buffer_len];

    // SAFETY: `buffer` holds `buffer_size` writable bytes.
    let copied = unsafe {
        CFStringGetCString(
            value,
            buffer.as_mut_ptr(),
            buffer_size,
            K_CF_STRING_ENCODING_UTF8,
        )
    };
    if copied == 0 {
        return Err(CfStringError::ConversionFailed);
    }

    // SAFETY: `CFStringGetCString` succeeded, so `buffer` is NUL-terminated.
    c_str_to_string(unsafe { CStr::from_ptr(buffer.as_ptr()) })
}

fn c_str_to_string(value: &CStr) -> Result<String, CfStringError> {
    value
        .to_str()
        .map(str::to_owned)
        .map_err(|_| CfStringError::InvalidUtf8)
}

struct OwnedCf {
    ptr: NonNull<c_void>,
}

impl OwnedCf {
    /// # Safety
    ///
    /// `ptr` must be null or a CF object the caller owns under the Create or Copy rule.
    unsafe fn from_create(ptr: CFTypeRef, operation: &'static str) -> Result<Self, Error> {
        NonNull::new(ptr.cast_mut())
            .map(|ptr| Self { ptr })
            .ok_or(Error::NullResult(operation))
    }

    fn as_ptr(&self) -> CFTypeRef {
        self.ptr.as_ptr().cast_const()
    }
}

impl Drop for OwnedCf {
    fn drop(&mut self) {
        // SAFETY: `self` owns one reference to a live CF object.
        unsafe { CFRelease(self.as_ptr()) }
    }
}

#[derive(Debug)]
pub enum Error {
    MissingProperty(&'static str),
    NegativeCount(CFIndex),
    NullResult(&'static str),
    OsStatus(&'static str, OSStatus),
    StringProperty {
        property: &'static str,
        reason: CfStringError,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingProperty(property) => {
                write!(
                    formatter,
                    "input source property {property} is missing or invalid"
                )
            }
            Self::NegativeCount(count) => {
                write!(formatter, "CFArrayGetCount returned negative count {count}")
            }
            Self::NullResult(operation) => write!(formatter, "{operation} returned null"),
            Self::OsStatus(operation, status) => write!(formatter, "{operation} failed: {status}"),
            Self::StringProperty { property, reason } => {
                write!(
                    formatter,
                    "input source property {property} is unreadable: {reason}"
                )
            }
        }
    }
}

#[derive(Debug)]
pub enum CfStringError {
    InvalidUtf8,
    SizeOutOfRange(CFIndex),
    ConversionFailed,
}

impl fmt::Display for CfStringError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUtf8 => formatter.write_str("value is not valid UTF-8"),
            Self::SizeOutOfRange(size) => {
                write!(formatter, "UTF-8 size {size} is out of range")
            }
            Self::ConversionFailed => formatter.write_str("UTF-8 conversion failed"),
        }
    }
}
