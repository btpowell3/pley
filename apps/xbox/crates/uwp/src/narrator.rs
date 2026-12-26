//! Narrator, the system's screen reader. The app draws everything itself, so Narrator sees one
//! element, the window's; what the interface says of the page and of what has focus is read as
//! that element's notifications, the newest cutting off the one before.

use std::ptr::null_mut;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows::Foundation::TypedEventHandler;
use windows::UI::Core::{AutomationProviderRequestedEventArgs, CoreWindow};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IRawElementProviderFragment, IRawElementProviderFragment_Impl, IRawElementProviderFragmentRoot,
    IRawElementProviderFragmentRoot_Impl, IRawElementProviderSimple, IRawElementProviderSimple_Impl, NavigateDirection,
    NotificationKind_Other, NotificationProcessing_ImportantMostRecent, ProviderOptions,
    ProviderOptions_ServerSideProvider, UIA_ControlTypePropertyId, UIA_HasKeyboardFocusPropertyId,
    UIA_IsKeyboardFocusablePropertyId, UIA_NamePropertyId, UIA_PATTERN_ID, UIA_PROPERTY_ID, UIA_WindowControlTypeId,
    UiaClientsAreListening, UiaRaiseNotificationEvent, UiaRect,
};
use windows::core::{BSTR, Error, IInspectable, IUnknown, IUnknownImpl, Interface, Result, implement};

/// Whether anyone listens is asked at most this often.
const ASK_EVERY: Duration = Duration::from_millis(500);

/// What the interface says, on its way to Narrator.
#[derive(Clone)]
pub struct Narrator {
    element: Shown,
    said: Arc<Mutex<String>>,
    listening: Arc<Mutex<Option<(Instant, bool)>>>,
}

impl Narrator {
    /// Answers for `window` when the system asks what is in it.
    pub(crate) fn new(window: &CoreWindow) -> Result<Narrator> {
        let said = Arc::new(Mutex::new(String::from("Pley")));
        let host = window.AutomationHostProvider()?.cast()?;
        let element = Shown(Element { host, said: said.clone() }.into());
        let given = element.clone();
        window.AutomationProviderRequested(
            &TypedEventHandler::<CoreWindow, AutomationProviderRequestedEventArgs>::new(move |_, args| {
                let args = args.ok()?;
                args.SetAutomationProvider(&given.get().cast::<IInspectable>()?)?;
                args.SetHandled(true)
            }),
        )?;
        Ok(Narrator { element, said, listening: Arc::default() })
    }

    /// Whether Narrator is on.
    pub(crate) fn listening(&self) -> bool {
        let mut last = self.listening.lock().unwrap_or_else(PoisonError::into_inner);
        match *last {
            Some((at, on)) if at.elapsed() < ASK_EVERY => on,
            _ => {
                // SAFETY: no arguments; it only looks.
                let on = unsafe { UiaClientsAreListening() }.as_bool();
                *last = Some((Instant::now(), on));
                on
            }
        }
    }

    /// Reads `text` aloud, cutting off what it was reading.
    pub(crate) fn say(&self, text: &str) {
        *self.said.lock().unwrap_or_else(PoisonError::into_inner) = text.into();
        // SAFETY: the element lives as long as this.
        let raised = unsafe {
            UiaRaiseNotificationEvent(
                self.element.get(),
                NotificationKind_Other,
                NotificationProcessing_ImportantMostRecent,
                &BSTR::from(text),
                &BSTR::from("pley"),
            )
        };
        if let Err(e) = raised {
            log::debug!("Narrator wasn't told: {e}");
        }
    }
}

/// The element as Windows holds it.
#[derive(Clone)]
struct Shown(IRawElementProviderSimple);

// SAFETY: it is this module's own `Element`, whose words are behind a mutex and whose host's
// provider is only handed on.
unsafe impl Send for Shown {}
// SAFETY: as above.
unsafe impl Sync for Shown {}

impl Shown {
    fn get(&self) -> &IRawElementProviderSimple {
        &self.0
    }
}

/// The window's one element, named by what was said last.
#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IRawElementProviderFragmentRoot)]
struct Element {
    host: IRawElementProviderSimple,
    said: Arc<Mutex<String>>,
}

/// Nothing: a null answer, which isn't a failure.
fn none<T>() -> Result<T> {
    Err(Error::empty())
}

impl IRawElementProviderSimple_Impl for Element_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }

    fn GetPatternProvider(&self, _pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        none()
    }

    fn GetPropertyValue(&self, property: UIA_PROPERTY_ID) -> Result<VARIANT> {
        #[allow(non_upper_case_globals)]
        Ok(match property {
            UIA_NamePropertyId => VARIANT::from(self.said.lock().unwrap_or_else(PoisonError::into_inner).as_str()),
            UIA_ControlTypePropertyId => VARIANT::from(UIA_WindowControlTypeId.0),
            UIA_IsKeyboardFocusablePropertyId | UIA_HasKeyboardFocusPropertyId => VARIANT::from(true),
            _ => VARIANT::default(),
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        Ok(self.host.clone())
    }
}

impl IRawElementProviderFragment_Impl for Element_Impl {
    fn Navigate(&self, _direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        none()
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        Ok(null_mut())
    }

    /// The window's own, which the host's provider knows.
    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(UiaRect::default())
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(self.to_interface())
    }
}

impl IRawElementProviderFragmentRoot_Impl for Element_Impl {
    fn ElementProviderFromPoint(&self, _x: f64, _y: f64) -> Result<IRawElementProviderFragment> {
        Ok(self.to_interface())
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        Ok(self.to_interface())
    }
}
