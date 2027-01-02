//! Tells screen readers and other assistive programs about the controls, through UI Automation.
//!
//! A provider only holds the window and the control's number, and looks everything else up when asked. Windows asks on
//! the window's own thread.
// Microsoft's constants keep their names.
#![allow(non_upper_case_globals)]
use crate::{
    node::{Event, Id, Kind, Layer, Node, Track},
    window::{Window, find},
};
use std::{cell::Ref, rc::Rc};
use windows::{
    Win32::{
        Foundation::*,
        System::{
            Com::SAFEARRAY,
            Ole::{SafeArrayCreateVector, SafeArrayPutElement},
            Variant::*,
        },
        UI::Accessibility::*,
    },
    core::{BOOL, BSTR, Error, HRESULT, IUnknownImpl, Interface, Result, implement},
};

const ROOT: usize = usize::MAX;

/// The window itself, or one of its parts. Parts without a number are found by their place, and count as gone when
/// another text has taken it.
#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot,
    IInvokeProvider,
    IToggleProvider,
    IExpandCollapseProvider,
    ISelectionItemProvider,
    ISelectionProvider,
    IRangeValueProvider,
    IValueProvider,
    IScrollItemProvider
)]
struct Element {
    hwnd: isize,
    id: Id,
    place: usize,
    name: String,
}

fn gone_error() -> Error {
    Error::from_hresult(HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32))
}

/// Tells UI Automation that there is nothing, which is not a failure.
fn nothing() -> Error {
    Error::empty()
}

fn listed(node: &Node) -> bool {
    !matches!(
        node.kind,
        Kind::Icon { .. } | Kind::Card | Kind::Notice { .. } | Kind::Smoke | Kind::Divider | Kind::Swatch { .. }
    )
}

fn element(window: &Window, place: usize) -> Element {
    let nodes = window.nodes();
    let node = nodes.get(place);
    Element {
        hwnd: window.hwnd().0 as isize,
        id: node.map_or(0, |n| n.id),
        place: if node.is_some() { place } else { ROOT },
        name: node.map_or_else(String::new, |n| n.name.clone()),
    }
}

fn by_id(window: &Window, id: Id) -> Option<IRawElementProviderSimple> {
    let place = window.nodes().iter().position(|n| n.id == id && id != 0)?;
    Some(element(window, place).into())
}

/// An array of 32-bit numbers, which the caller releases.
fn numbers(values: &[i32]) -> Result<*mut SAFEARRAY> {
    // SAFETY: The array is created with room for every value.
    unsafe {
        let array = SafeArrayCreateVector(VT_I4, 0, values.len() as u32);
        if array.is_null() {
            return Err(E_OUTOFMEMORY.into());
        }
        for (i, value) in values.iter().enumerate() {
            SafeArrayPutElement(array, &(i as i32), (&raw const *value).cast())?;
        }
        Ok(array)
    }
}

impl Element {
    fn window(&self) -> Result<Rc<Window>> {
        find(HWND(self.hwnd as _)).ok_or_else(gone_error)
    }

    fn place(&self, window: &Window) -> Result<usize> {
        let nodes = window.nodes();
        if self.id != 0 {
            return nodes.iter().position(|n| n.id == self.id).ok_or_else(gone_error);
        }
        match nodes.get(self.place) {
            Some(node) if node.id == 0 && node.name == self.name => Ok(self.place),
            _ => Err(gone_error()),
        }
    }

    fn read<T>(&self, read: impl FnOnce(&Window, &Node) -> T) -> Result<T> {
        let window = self.window()?;
        let place = self.place(&window)?;
        let node = Ref::map(window.nodes(), |nodes| &nodes[place]);
        Ok(read(&window, &node))
    }

    fn act(&self, event: impl FnOnce(&Node) -> Option<Event>) -> Result<()> {
        let window = self.window()?;
        let (enabled, event) = self.read(|_, n| (n.enabled, event(n)))?;
        if !enabled {
            return Err(Error::from_hresult(HRESULT(UIA_E_ELEMENTNOTENABLED as i32)));
        }
        match event {
            Some(event) => window.deliver(self.id, event),
            None => window.activate_control(self.id),
        }
        Ok(())
    }

    fn root(&self) -> bool {
        self.place == ROOT
    }
}

/// The parts directly below `parent`: a dialog's parts belong to the dialog, all others to the window.
fn children(nodes: &[Node], parent: usize) -> Vec<usize> {
    let dialog = |n: &Node| matches!(n.kind, Kind::Dialog { .. });
    let inside = nodes.get(parent).is_some_and(dialog);
    (0..nodes.len())
        .filter(|&i| listed(&nodes[i]))
        .filter(|&i| {
            let owned = nodes[i].layer == Layer::Dialog && !dialog(&nodes[i]);
            if inside { owned } else { parent == ROOT && !owned }
        })
        .collect()
}

fn parent(nodes: &[Node], place: usize) -> usize {
    let dialog = |n: &Node| matches!(n.kind, Kind::Dialog { .. });
    if nodes[place].layer == Layer::Dialog && !dialog(&nodes[place]) {
        nodes.iter().position(dialog).unwrap_or(ROOT)
    } else {
        ROOT
    }
}

fn control_type(kind: &Kind) -> UIA_CONTROLTYPE_ID {
    match kind {
        Kind::Dialog { .. } => UIA_WindowControlTypeId,
        Kind::Tab { .. } | Kind::Row { .. } => UIA_ListItemControlTypeId,
        Kind::Check { .. } => UIA_CheckBoxControlTypeId,
        Kind::Combo { .. } => UIA_ComboBoxControlTypeId,
        Kind::Slider { .. } | Kind::Spectrum { .. } => UIA_SliderControlTypeId,
        Kind::Field { .. } => UIA_EditControlTypeId,
        Kind::Progress { .. } => UIA_ProgressBarControlTypeId,
        Kind::MenuItem { .. } => UIA_MenuItemControlTypeId,
        Kind::Button { look: crate::node::Look::Link, .. } => UIA_HyperlinkControlTypeId,
        Kind::Button { .. } | Kind::Toggle { .. } | Kind::CardButton { .. } | Kind::Color { .. } => {
            UIA_ButtonControlTypeId
        }
        _ => UIA_TextControlTypeId,
    }
}

/// What a control's value is in words.
fn value(node: &Node) -> Option<String> {
    Some(match &node.kind {
        Kind::Combo { options, index, .. } => (*options.get(*index)?).to_owned(),
        Kind::Field { text, .. } => text.clone(),
        Kind::Color { color, .. } => crate::picker::to_hex(*color),
        Kind::Spectrum { .. } => node.help.clone(),
        _ => return None,
    })
}

fn is_menu(window: &Window) -> bool {
    window.nodes().iter().any(|n| matches!(n.kind, Kind::MenuItem { .. }))
}

fn is_list(window: &Window) -> bool {
    window.nodes().iter().any(|n| matches!(n.kind, Kind::Row { .. }))
}

impl IRawElementProviderSimple_Impl for Element_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading)
    }

    fn GetPatternProvider(&self, pattern: UIA_PATTERN_ID) -> Result<windows::core::IUnknown> {
        if self.root() {
            let window = self.window()?;
            return match pattern {
                UIA_SelectionPatternId if is_list(&window) => Ok(self.to_interface::<ISelectionProvider>().cast()?),
                _ => Err(nothing()),
            };
        }
        let fits = self.read(|_, node| match node.kind {
            Kind::Button { .. } | Kind::CardButton { .. } => pattern == UIA_InvokePatternId,
            Kind::MenuItem { checked, .. } => {
                pattern == UIA_InvokePatternId || (pattern == UIA_TogglePatternId && checked.is_some())
            }
            Kind::Toggle { .. } | Kind::Check { .. } => pattern == UIA_TogglePatternId,
            Kind::Combo { .. } | Kind::Color { .. } => {
                pattern == UIA_ExpandCollapsePatternId || pattern == UIA_ValuePatternId
            }
            Kind::Tab { .. } | Kind::Row { .. } => {
                pattern == UIA_SelectionItemPatternId || pattern == UIA_InvokePatternId
            }
            Kind::Slider { .. } | Kind::Progress { fraction: Some(_) } => pattern == UIA_RangeValuePatternId,
            Kind::Field { .. } | Kind::Spectrum { .. } => pattern == UIA_ValuePatternId,
            _ => false,
        } || (pattern == UIA_ScrollItemPatternId && node.layer == Layer::Scroll))?;
        if !fits {
            return Err(nothing());
        }
        match pattern {
            UIA_InvokePatternId => self.to_interface::<IInvokeProvider>().cast(),
            UIA_TogglePatternId => self.to_interface::<IToggleProvider>().cast(),
            UIA_ExpandCollapsePatternId => self.to_interface::<IExpandCollapseProvider>().cast(),
            UIA_SelectionItemPatternId => self.to_interface::<ISelectionItemProvider>().cast(),
            UIA_RangeValuePatternId => self.to_interface::<IRangeValueProvider>().cast(),
            UIA_ValuePatternId => self.to_interface::<IValueProvider>().cast(),
            _ => self.to_interface::<IScrollItemProvider>().cast(),
        }
    }

    fn GetPropertyValue(&self, property: UIA_PROPERTY_ID) -> Result<VARIANT> {
        if self.root() {
            let window = self.window()?;
            return Ok(match property {
                UIA_ControlTypePropertyId if is_menu(&window) => UIA_MenuControlTypeId.0.into(),
                UIA_ControlTypePropertyId if is_list(&window) => UIA_ListControlTypeId.0.into(),
                _ => VARIANT::default(),
            });
        }
        self.read(|window, node| match property {
            UIA_NamePropertyId => BSTR::from(&node.name).into(),
            UIA_HelpTextPropertyId | UIA_FullDescriptionPropertyId if !node.help.is_empty() => {
                BSTR::from(&node.help).into()
            }
            UIA_ControlTypePropertyId => control_type(&node.kind).0.into(),
            UIA_LocalizedControlTypePropertyId => match node.kind {
                Kind::Toggle { .. } => BSTR::from("toggle switch").into(),
                Kind::Color { .. } => BSTR::from("color button").into(),
                Kind::Spectrum { .. } => BSTR::from("color field").into(),
                _ => VARIANT::default(),
            },
            UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => true.into(),
            UIA_IsEnabledPropertyId => node.enabled.into(),
            UIA_IsKeyboardFocusablePropertyId => (node.interactive() && node.enabled).into(),
            UIA_HasKeyboardFocusPropertyId => (node.id != 0 && window.focused() == node.id).into(),
            UIA_IsDialogPropertyId => matches!(node.kind, Kind::Dialog { .. }).into(),
            UIA_IsOffscreenPropertyId => {
                let r = window.screen_rect(node);
                (r.bottom <= r.top).into()
            }
            UIA_HeadingLevelPropertyId => match node.kind {
                Kind::Text { heading: true, style: crate::canvas::Style::Title, .. } => HeadingLevel1.0.into(),
                Kind::Text { heading: true, .. } => HeadingLevel2.0.into(),
                _ => VARIANT::default(),
            },
            UIA_LiveSettingPropertyId if matches!(node.kind, Kind::Text { tone: crate::node::Tone::Critical, .. }) => {
                Assertive.0.into()
            }
            UIA_PositionInSetPropertyId | UIA_SizeOfSetPropertyId => {
                let kind = std::mem::discriminant(&node.kind);
                let set = matches!(node.kind, Kind::Tab { .. } | Kind::Row { .. } | Kind::MenuItem { .. });
                let nodes = window.nodes();
                let mut same = nodes.iter().filter(|n| std::mem::discriminant(&n.kind) == kind);
                match (set, property) {
                    (false, _) => VARIANT::default(),
                    (_, UIA_SizeOfSetPropertyId) => (same.count() as i32).into(),
                    _ => (same.position(|n| n.id == node.id).unwrap_or(0) as i32 + 1).into(),
                }
            }
            _ => VARIANT::default(),
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        if !self.root() {
            return Err(nothing());
        }
        // SAFETY: Accepts any window handle and fails for those that are gone.
        unsafe { UiaHostProviderFromHwnd(HWND(self.hwnd as _)) }
    }
}

impl IRawElementProviderFragment_Impl for Element_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let window = self.window()?;
        let target = {
            let nodes = window.nodes();
            let here = if self.root() { ROOT } else { self.place(&window)? };
            let sibling = |step: isize| {
                if here == ROOT {
                    return None;
                }
                let all = children(&nodes, parent(&nodes, here));
                let at = all.iter().position(|&i| i == here)?;
                all.get(at.checked_add_signed(step)?).copied()
            };
            match direction {
                NavigateDirection_Parent => (here != ROOT).then(|| parent(&nodes, here)),
                NavigateDirection_FirstChild => children(&nodes, here).first().copied(),
                NavigateDirection_LastChild => children(&nodes, here).last().copied(),
                NavigateDirection_NextSibling => sibling(1),
                NavigateDirection_PreviousSibling => sibling(-1),
                _ => None,
            }
        };
        target.map(|place| element(&window, place).into()).ok_or_else(nothing)
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        if self.root() {
            return Ok(std::ptr::null_mut());
        }
        let own = if self.id != 0 { self.id as i32 } else { -1 - self.place as i32 };
        numbers(&[UiaAppendRuntimeId as i32, own])
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        if self.root() {
            return Ok(UiaRect::default());
        }
        self.read(|window, node| {
            let r = window.screen_rect(node);
            let [left, top, width, height] = [r.left, r.top, r.right - r.left, r.bottom - r.top].map(f64::from);
            UiaRect { left, top, width, height }
        })
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        if !self.root() {
            self.window()?.focus_from_outside(self.id);
        }
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(element(&*self.window()?, ROOT).into())
    }
}

impl IRawElementProviderFragmentRoot_Impl for Element_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let window = self.window()?;
        let place = {
            let nodes = window.nodes();
            let dialog = nodes.iter().any(|n| n.layer == Layer::Dialog);
            nodes
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, n)| listed(n) && (n.layer == Layer::Dialog) == dialog)
                .find(|(_, n)| {
                    let r = window.screen_rect(n);
                    (f64::from(r.left)..f64::from(r.right)).contains(&x)
                        && (f64::from(r.top)..f64::from(r.bottom)).contains(&y)
                })
                .map_or(ROOT, |(i, _)| i)
        };
        Ok(element(&window, place).into())
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        let window = self.window()?;
        let id = window.focused();
        let place = window.nodes().iter().position(|n| n.id == id && id != 0).ok_or_else(nothing)?;
        Ok(element(&window, place).into())
    }
}

impl IInvokeProvider_Impl for Element_Impl {
    fn Invoke(&self) -> Result<()> {
        self.act(|_| None)
    }
}

impl IToggleProvider_Impl for Element_Impl {
    fn Toggle(&self) -> Result<()> {
        self.act(|_| None)
    }

    fn ToggleState(&self) -> Result<ToggleState> {
        self.read(|_, node| match node.kind {
            Kind::Toggle { on: true } | Kind::Check { on: true } | Kind::MenuItem { checked: Some(true), .. } => {
                ToggleState_On
            }
            _ => ToggleState_Off,
        })
    }
}

impl IExpandCollapseProvider_Impl for Element_Impl {
    fn Expand(&self) -> Result<()> {
        if self.ExpandCollapseState()? == ExpandCollapseState_Collapsed { self.act(|_| None) } else { Ok(()) }
    }

    fn Collapse(&self) -> Result<()> {
        if self.ExpandCollapseState()? == ExpandCollapseState_Expanded {
            self.window()?.close_popup();
        }
        Ok(())
    }

    fn ExpandCollapseState(&self) -> Result<ExpandCollapseState> {
        let open = self.window()?.has_popup(self.id);
        Ok(if open { ExpandCollapseState_Expanded } else { ExpandCollapseState_Collapsed })
    }
}

impl ISelectionItemProvider_Impl for Element_Impl {
    fn Select(&self) -> Result<()> {
        self.act(|_| None)
    }

    fn AddToSelection(&self) -> Result<()> {
        Err(Error::from_hresult(HRESULT(UIA_E_INVALIDOPERATION as i32)))
    }

    fn RemoveFromSelection(&self) -> Result<()> {
        Err(Error::from_hresult(HRESULT(UIA_E_INVALIDOPERATION as i32)))
    }

    fn IsSelected(&self) -> Result<BOOL> {
        self.read(|_, node| matches!(node.kind, Kind::Tab { selected: true, .. } | Kind::Row { selected: true }).into())
    }

    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> {
        Ok(element(&*self.window()?, ROOT).into())
    }
}

impl ISelectionProvider_Impl for Element_Impl {
    fn GetSelection(&self) -> Result<*mut SAFEARRAY> {
        let window = self.window()?;
        let selected = window.nodes().iter().find(|n| matches!(n.kind, Kind::Row { selected: true })).map(|n| n.id);
        let found = selected.and_then(|id| by_id(&window, id));
        // SAFETY: The array takes its own reference to the one provider that it has room for.
        unsafe {
            let array = SafeArrayCreateVector(VT_UNKNOWN, 0, found.iter().count() as u32);
            if array.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            if let Some(provider) = found {
                SafeArrayPutElement(array, &0, provider.as_raw())?;
            }
            Ok(array)
        }
    }

    fn CanSelectMultiple(&self) -> Result<BOOL> {
        Ok(false.into())
    }

    fn IsSelectionRequired(&self) -> Result<BOOL> {
        Ok(true.into())
    }
}

impl IRangeValueProvider_Impl for Element_Impl {
    fn SetValue(&self, value: f64) -> Result<()> {
        self.act(|node| {
            let Kind::Slider { last, range, .. } = node.kind else { return None };
            let share = (value - range.0) / (range.1 - range.0);
            Some(Event::Step((share * f64::from(last)).round().clamp(0., f64::from(last)) as i32))
        })
    }

    fn Value(&self) -> Result<f64> {
        self.read(|_, node| match node.kind {
            Kind::Slider { value, .. } => value,
            Kind::Progress { fraction } => f64::from(fraction.unwrap_or(0.)) * 100.,
            _ => 0.,
        })
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        self.read(|_, node| (!node.enabled || matches!(node.kind, Kind::Progress { .. })).into())
    }

    fn Maximum(&self) -> Result<f64> {
        self.read(|_, node| if let Kind::Slider { range, .. } = node.kind { range.1 } else { 100. })
    }

    fn Minimum(&self) -> Result<f64> {
        self.read(|_, node| if let Kind::Slider { range, .. } = node.kind { range.0 } else { 0. })
    }

    fn LargeChange(&self) -> Result<f64> {
        self.read(|_, node| match node.kind {
            Kind::Slider { last, page, range, .. } => (range.1 - range.0) / f64::from(last.max(1)) * f64::from(page),
            _ => 0.,
        })
    }

    fn SmallChange(&self) -> Result<f64> {
        self.read(|_, node| match node.kind {
            Kind::Slider { last, range, .. } => (range.1 - range.0) / f64::from(last.max(1)),
            _ => 0.,
        })
    }
}

impl IValueProvider_Impl for Element_Impl {
    fn SetValue(&self, text: &windows::core::PCWSTR) -> Result<()> {
        if text.is_null() {
            return Err(Error::from(E_INVALIDARG));
        }
        // SAFETY: UI Automation passes a terminated string, and it is not null.
        let text = unsafe { text.to_string() }.map_err(|_| Error::from(E_INVALIDARG))?;
        let window = self.window()?;
        let wrong = || Error::from(E_INVALIDARG);
        let event = self.read(|_, node| match &node.kind {
            Kind::Field { .. } => Some(Event::Typing(text.clone())),
            Kind::Combo { options, .. } => options.iter().position(|o| *o == text).map(Event::Choice),
            Kind::Color { .. } => crate::picker::from_hex(&text).map(Event::Color),
            _ => None,
        })?;
        window.deliver(self.id, event.ok_or_else(wrong)?);
        Ok(())
    }

    fn Value(&self) -> Result<BSTR> {
        self.read(|_, node| value(node).unwrap_or_default().into())
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        self.read(|_, node| (!node.enabled || matches!(node.kind, Kind::Spectrum { .. })).into())
    }
}

impl IScrollItemProvider_Impl for Element_Impl {
    fn ScrollIntoView(&self) -> Result<()> {
        self.window()?.reveal(self.id);
        Ok(())
    }
}

/// Answers Windows when a program asks for the window's contents.
pub fn object(window: &Window, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    if l.0 as i32 != UiaRootObjectId {
        return None;
    }
    let root: IRawElementProviderSimple = element(window, ROOT).into();
    // SAFETY: The values are those of the message being answered.
    Some(unsafe { UiaReturnRawElementProvider(window.hwnd(), w, l, &root) })
}

fn listening() -> bool {
    // Without this check, the library would be loaded for every window although hardly anyone needs it.
    // SAFETY: Takes no arguments.
    unsafe { UiaClientsAreListening() }.as_bool()
}

pub fn focused(window: &Window, id: Id) {
    if listening()
        && window.focused() == id
        && let Some(provider) = by_id(window, id)
    {
        // SAFETY: A provider of this window.
        unsafe {
            let _ = UiaRaiseAutomationEvent(&provider, UIA_AutomationFocusChangedEventId);
        }
    }
}

pub fn expanded(window: &Window, id: Id, open: bool) {
    if !listening() {
        return;
    }
    let state = |open| if open { ExpandCollapseState_Expanded } else { ExpandCollapseState_Collapsed }.0.into();
    if let Some(provider) = by_id(window, id) {
        // SAFETY: A provider of this window and two local values.
        unsafe {
            let property = UIA_ExpandCollapseExpandCollapseStatePropertyId;
            let _ = UiaRaiseAutomationPropertyChangedEvent(&provider, property, &state(!open), &state(open));
        }
    }
}

/// Reports what differs between the controls before and after a change.
pub fn changed(window: &Window, old: &[Node]) {
    if !listening() {
        return;
    }
    let mut news: Vec<(Id, UIA_PROPERTY_ID, VARIANT, VARIANT)> = Vec::new();
    let mut alerts = Vec::new();
    let structure = {
        let nodes = window.nodes();
        for (place, node) in nodes.iter().enumerate() {
            let before = old.iter().find(|n| n.id == node.id && n.id != 0);
            if before.is_none() && matches!(node.kind, Kind::Text { tone: crate::node::Tone::Critical, .. }) {
                let known = old.iter().any(|n| n.name == node.name);
                if !known {
                    alerts.push(place);
                }
            }
            let Some(before) = before else { continue };
            match (&before.kind, &node.kind) {
                (Kind::Toggle { on: a }, Kind::Toggle { on: b }) | (Kind::Check { on: a }, Kind::Check { on: b })
                    if a != b =>
                {
                    let state = |on| if on { ToggleState_On } else { ToggleState_Off }.0.into();
                    news.push((node.id, UIA_ToggleToggleStatePropertyId, state(*a), state(*b)));
                }
                (
                    Kind::Slider { value: a, .. },
                    Kind::Slider { value: b, track: Track::Plain | Track::Value(_), .. },
                ) if a != b => {
                    news.push((node.id, UIA_RangeValueValuePropertyId, (*a).into(), (*b).into()));
                }
                (Kind::Tab { selected: false, .. }, Kind::Tab { selected: true, .. }) => {
                    news.push((node.id, UIA_SelectionItemIsSelectedPropertyId, false.into(), true.into()));
                }
                _ => {
                    if let (Some(a), Some(b)) = (value(before), value(node))
                        && a != b
                    {
                        let text = |t: String| BSTR::from(t).into();
                        news.push((node.id, UIA_ValueValuePropertyId, text(a), text(b)));
                    }
                }
            }
            if before.enabled != node.enabled {
                news.push((node.id, UIA_IsEnabledPropertyId, before.enabled.into(), node.enabled.into()));
            }
        }
        old.len() != nodes.len() || old.iter().zip(&*nodes).any(|(a, b)| a.id != b.id)
    };
    // SAFETY: Providers of this window and local values.
    unsafe {
        if structure {
            let root: IRawElementProviderSimple = element(window, ROOT).into();
            let _ =
                UiaRaiseStructureChangedEvent(&root, StructureChangeType_ChildrenInvalidated, std::ptr::null_mut(), 0);
        }
        for (id, property, before, after) in news {
            if let Some(provider) = by_id(window, id) {
                let _ = UiaRaiseAutomationPropertyChangedEvent(&provider, property, &before, &after);
            }
        }
        for place in alerts {
            let provider: IRawElementProviderSimple = element(window, place).into();
            let _ = UiaRaiseAutomationEvent(&provider, UIA_LiveRegionChangedEventId);
        }
    }
}

/// Lets assistive programs forget a window that is being destroyed.
pub fn gone(hwnd: HWND) {
    if listening() {
        // SAFETY: These values are the documented way to release everything that belongs to a window.
        unsafe {
            let _ = UiaReturnRawElementProvider(hwnd, WPARAM(0), LPARAM(0), None::<&IRawElementProviderSimple>);
        }
    }
}
