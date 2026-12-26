use {
    gloo_utils::window,
    js_sys::{
        Array,
        Function,
        Object,
        Reflect,
    },
    rooting::{
        El,
        el_from_raw,
    },
    wasm_bindgen::{
        JsCast,
        JsValue,
    },
};

include!(concat!(env!("OUT_DIR"), "/presentation.rs"));

pub trait PresentationArg {
    fn presentation_arg_js(&self) -> JsValue;
}

impl PresentationArg for bool {
    fn presentation_arg_js(&self) -> JsValue {
        return JsValue::from_bool(*self);
    }
}

impl PresentationArg for El {
    fn presentation_arg_js(&self) -> JsValue {
        return self.raw().into();
    }
}

impl<T: PresentationArg> PresentationArg for Option<T> {
    fn presentation_arg_js(&self) -> JsValue {
        match self {
            Some(value) => return value.presentation_arg_js(),
            None => return JsValue::UNDEFINED,
        }
    }
}

impl PresentationArg for String {
    fn presentation_arg_js(&self) -> JsValue {
        return JsValue::from_str(self);
    }
}

impl<T: PresentationArg> PresentationArg for Vec<T> {
    fn presentation_arg_js(&self) -> JsValue {
        return self.iter().map(|value| value.presentation_arg_js()).collect::<Array>().into();
    }
}

pub trait PresentationRet {
    fn presentation_ret_js(value: JsValue) -> Self;
}

impl PresentationRet for El {
    fn presentation_ret_js(value: JsValue) -> Self {
        return el_from_raw(value.dyn_into().unwrap());
    }
}

impl<T: PresentationRet> PresentationRet for Vec<T> {
    fn presentation_ret_js(value: JsValue) -> Self {
        return value.dyn_into::<Array>().unwrap().iter().map(T::presentation_ret_js).collect();
    }
}

fn presentation_call(name: &str, args: &Object) -> JsValue {
    let presentation = Reflect::get(&window(), &JsValue::from_str("mermanPresentation")).unwrap();
    let function = Reflect::get(&presentation, &JsValue::from_str(name)).unwrap().dyn_into::<Function>().unwrap();
    return function.call1(&presentation, args).unwrap();
}

fn presentation_get(value: &JsValue, key: &str) -> JsValue {
    return Reflect::get(value, &JsValue::from_str(key)).unwrap();
}

fn presentation_set(object: &Object, key: &str, value: &dyn PresentationArg) {
    Reflect::set(object, &JsValue::from_str(key), &value.presentation_arg_js()).unwrap();
    return;
}
