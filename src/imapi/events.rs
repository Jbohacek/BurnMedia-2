//! Příjemci událostí (event sinks) IMAPI2.
//!
//! IMAPI2 hlásí průběh přes connection pointy. Událost může přijít buď přes
//! `IDispatch::Invoke` (typické), nebo přímým voláním metody `Update`
//! ve vtable – implementujeme obojí, aby to fungovalo v každém případě.

use windows::core::{implement, Interface, Ref, Result, BSTR, GUID, PCWSTR};
use windows::Win32::Foundation::{DISP_E_MEMBERNOTFOUND, E_NOTIMPL};
use windows::Win32::Storage::Imapi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::*;

// ---------------------------------------------------------------------------
// Data zasílaná z událostí
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct WriteProgress {
    pub action: i32,
    pub elapsed: i32,
    pub remaining: i32,
    pub total_time: i32,
    pub start_lba: i32,
    pub sector_count: i32,
    pub last_written_lba: i32,
    pub total_buffer: i32,
    pub used_buffer: i32,
}

pub type WriteCallback = Box<dyn Fn(&IDiscFormat2Data, WriteProgress) + Send + Sync>;
pub type FsCallback = Box<dyn Fn(&str, i32, i32) + Send + Sync>;
pub type EraseCallback = Box<dyn Fn(&IDiscFormat2Erase, i32, i32) + Send + Sync>;

// ---------------------------------------------------------------------------
// Pomocné funkce pro DISPPARAMS
// ---------------------------------------------------------------------------

/// Argumenty v DISPPARAMS jsou uložené v obráceném pořadí.
unsafe fn arg(params: *const DISPPARAMS, index_from_left: usize) -> Option<&'static VARIANT> {
    unsafe {
        let p = params.as_ref()?;
        let n = p.cArgs as usize;
        if index_from_left >= n || p.rgvarg.is_null() {
            return None;
        }
        Some(&*p.rgvarg.add(n - 1 - index_from_left))
    }
}

unsafe fn arg_dispatch(params: *const DISPPARAMS, i: usize) -> Option<IDispatch> {
    unsafe {
        let v = arg(params, i)?;
        let a = &v.Anonymous.Anonymous;
        if a.vt == VT_DISPATCH {
            (*a.Anonymous.pdispVal).clone()
        } else if a.vt == VT_UNKNOWN {
            (*a.Anonymous.punkVal).as_ref().and_then(|u| u.cast().ok())
        } else if a.vt == VARENUM(VT_DISPATCH.0 | VT_BYREF.0) && !a.Anonymous.ppdispVal.is_null() {
            (*a.Anonymous.ppdispVal).clone()
        } else {
            None
        }
    }
}

unsafe fn arg_i32(params: *const DISPPARAMS, i: usize) -> i32 {
    unsafe {
        let Some(v) = arg(params, i) else { return 0 };
        let a = &v.Anonymous.Anonymous;
        match a.vt {
            VT_I4 | VT_INT | VT_UI4 | VT_UINT => a.Anonymous.lVal,
            VT_I2 | VT_UI2 => a.Anonymous.iVal as i32,
            VT_I8 | VT_UI8 => a.Anonymous.llVal as i32,
            _ => 0,
        }
    }
}

unsafe fn arg_string(params: *const DISPPARAMS, i: usize) -> String {
    unsafe {
        let Some(v) = arg(params, i) else { return String::new() };
        let a = &v.Anonymous.Anonymous;
        if a.vt == VT_BSTR {
            a.Anonymous.bstrVal.to_string()
        } else {
            String::new()
        }
    }
}

fn read_write_progress(progress: &IDispatch) -> Option<WriteProgress> {
    let args: IDiscFormat2DataEventArgs = progress.cast().ok()?;
    unsafe {
        Some(WriteProgress {
            action: args.CurrentAction().map(|a| a.0).unwrap_or(-1),
            elapsed: args.ElapsedTime().unwrap_or(0),
            remaining: args.RemainingTime().unwrap_or(0),
            total_time: args.TotalTime().unwrap_or(0),
            start_lba: args.StartLba().unwrap_or(0),
            sector_count: args.SectorCount().unwrap_or(0),
            last_written_lba: args.LastWrittenLba().unwrap_or(0),
            total_buffer: args.TotalSystemBuffer().unwrap_or(0),
            used_buffer: args.UsedSystemBuffer().unwrap_or(0),
        })
    }
}

macro_rules! dispatch_stubs {
    () => {
        fn GetTypeInfoCount(&self) -> Result<u32> {
            Ok(0)
        }
        fn GetTypeInfo(&self, _itinfo: u32, _lcid: u32) -> Result<ITypeInfo> {
            Err(E_NOTIMPL.into())
        }
        fn GetIDsOfNames(
            &self,
            _riid: *const GUID,
            _rgsznames: *const PCWSTR,
            _cnames: u32,
            _lcid: u32,
            _rgdispid: *mut i32,
        ) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
    };
}

// ---------------------------------------------------------------------------
// DDiscFormat2DataEvents – průběh zápisu
// ---------------------------------------------------------------------------

#[implement(DDiscFormat2DataEvents)]
pub struct DataWriteSink {
    cb: WriteCallback,
}

impl DataWriteSink {
    pub fn create(cb: WriteCallback) -> DDiscFormat2DataEvents {
        DataWriteSink { cb }.into()
    }
    fn handle(&self, object: Option<&IDispatch>, progress: Option<&IDispatch>) {
        let (Some(obj), Some(pr)) = (object, progress) else { return };
        let Ok(fmt) = obj.cast::<IDiscFormat2Data>() else { return };
        if let Some(p) = read_write_progress(pr) {
            (self.cb)(&fmt, p);
        }
    }
}

impl IDispatch_Impl for DataWriteSink_Impl {
    dispatch_stubs!();
    fn Invoke(
        &self,
        dispid: i32,
        _riid: *const GUID,
        _lcid: u32,
        _flags: DISPATCH_FLAGS,
        params: *const DISPPARAMS,
        _result: *mut VARIANT,
        _excep: *mut EXCEPINFO,
        _argerr: *mut u32,
    ) -> Result<()> {
        if dispid as u32 != DISPID_DDISCFORMAT2DATAEVENTS_UPDATE {
            return Err(DISP_E_MEMBERNOTFOUND.into());
        }
        unsafe {
            let obj = arg_dispatch(params, 0);
            let pr = arg_dispatch(params, 1);
            self.handle(obj.as_ref(), pr.as_ref());
        }
        Ok(())
    }
}

impl DDiscFormat2DataEvents_Impl for DataWriteSink_Impl {
    fn Update(&self, object: Ref<IDispatch>, progress: Ref<IDispatch>) -> Result<()> {
        self.handle(object.as_ref(), progress.as_ref());
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// DFileSystemImageEvents – průběh sestavení obrazu
// ---------------------------------------------------------------------------

#[implement(DFileSystemImageEvents)]
pub struct FsImageSink {
    cb: FsCallback,
}

impl FsImageSink {
    pub fn create(cb: FsCallback) -> DFileSystemImageEvents {
        FsImageSink { cb }.into()
    }
}

impl IDispatch_Impl for FsImageSink_Impl {
    dispatch_stubs!();
    fn Invoke(
        &self,
        dispid: i32,
        _riid: *const GUID,
        _lcid: u32,
        _flags: DISPATCH_FLAGS,
        params: *const DISPPARAMS,
        _result: *mut VARIANT,
        _excep: *mut EXCEPINFO,
        _argerr: *mut u32,
    ) -> Result<()> {
        if dispid as u32 != DISPID_DFILESYSTEMIMAGEEVENTS_UPDATE {
            return Err(DISP_E_MEMBERNOTFOUND.into());
        }
        unsafe {
            let file = arg_string(params, 1);
            let copied = arg_i32(params, 2);
            let total = arg_i32(params, 3);
            (self.cb)(&file, copied, total);
        }
        Ok(())
    }
}

impl DFileSystemImageEvents_Impl for FsImageSink_Impl {
    fn Update(&self, _object: Ref<IDispatch>, currentfile: &BSTR, copiedsectors: i32, totalsectors: i32) -> Result<()> {
        (self.cb)(&currentfile.to_string(), copiedsectors, totalsectors);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// DDiscFormat2EraseEvents – průběh mazání
// ---------------------------------------------------------------------------

#[implement(DDiscFormat2EraseEvents)]
pub struct EraseSink {
    cb: EraseCallback,
}

impl EraseSink {
    pub fn create(cb: EraseCallback) -> DDiscFormat2EraseEvents {
        EraseSink { cb }.into()
    }
    fn handle(&self, object: Option<&IDispatch>, elapsed: i32, total: i32) {
        let Some(obj) = object else { return };
        let Ok(fmt) = obj.cast::<IDiscFormat2Erase>() else { return };
        (self.cb)(&fmt, elapsed, total);
    }
}

impl IDispatch_Impl for EraseSink_Impl {
    dispatch_stubs!();
    fn Invoke(
        &self,
        dispid: i32,
        _riid: *const GUID,
        _lcid: u32,
        _flags: DISPATCH_FLAGS,
        params: *const DISPPARAMS,
        _result: *mut VARIANT,
        _excep: *mut EXCEPINFO,
        _argerr: *mut u32,
    ) -> Result<()> {
        if dispid as u32 != DISPID_IDISCFORMAT2ERASEEVENTS_UPDATE {
            return Err(DISP_E_MEMBERNOTFOUND.into());
        }
        unsafe {
            let obj = arg_dispatch(params, 0);
            self.handle(obj.as_ref(), arg_i32(params, 1), arg_i32(params, 2));
        }
        Ok(())
    }
}

impl DDiscFormat2EraseEvents_Impl for EraseSink_Impl {
    fn Update(&self, object: Ref<IDispatch>, elapsed: i32, total: i32) -> Result<()> {
        self.handle(object.as_ref(), elapsed, total);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Připojení k connection pointu (automatické odpojení při dropu)
// ---------------------------------------------------------------------------

pub struct Advise {
    cp: IConnectionPoint,
    cookie: u32,
}

impl Advise {
    pub fn connect<S: Interface, T: Interface>(source: &S, sink: &T) -> Result<Self> {
        unsafe {
            let cpc: IConnectionPointContainer = source.cast()?;
            let cp = cpc.FindConnectionPoint(&T::IID)?;
            let unk: windows::core::IUnknown = sink.cast()?;
            let cookie = cp.Advise(&unk)?;
            Ok(Advise { cp, cookie })
        }
    }
}

impl Drop for Advise {
    fn drop(&mut self) {
        unsafe {
            let _ = self.cp.Unadvise(self.cookie);
        }
    }
}
