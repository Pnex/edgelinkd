use pnex_flow_core::runtime::model::{Msg, Variant, js_non_finite_text};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyFloat, PyInt, PyList, PyString, PyTuple};
use serde_json::{Map, Value};

/// Turn the `{"$__el_type": "Number", "data": "NaN"}` tags of a value from Python into numbers.
pub fn restore_bridge_tags(value: &mut Variant) {
    match value {
        Variant::Object(map) => {
            let number = (map.len() == 2 && map.get("$__el_type").and_then(Variant::as_str) == Some("Number"))
                .then(|| map.get("data").and_then(Variant::as_str))
                .flatten()
                .and_then(|text| match text {
                    "NaN" => Some(f64::NAN),
                    "Infinity" => Some(f64::INFINITY),
                    "-Infinity" => Some(f64::NEG_INFINITY),
                    _ => None,
                });
            match number {
                Some(number) => *value = Variant::NonFinite(number),
                None => map.values_mut().for_each(restore_bridge_tags),
            }
        }
        Variant::Array(items) => items.iter_mut().for_each(restore_bridge_tags),
        _ => (),
    }
}

pub fn py_object_to_json_value(obj: &Bound<'_, PyAny>) -> PyResult<Value> {
    if let Ok(list) = obj.cast::<PyList>() {
        let mut json_list = Vec::new();
        for item in list.iter() {
            json_list.push(py_object_to_json_value(&item)?);
        }
        Ok(Value::Array(json_list))
    } else if let Ok(dict) = obj.cast::<PyDict>() {
        if dict.len() == 2 {
            let marker = dict.get_item("$__el_type")?;
            let data = dict.get_item("data")?;
            if marker.as_ref().and_then(|value| value.extract::<String>().ok()).as_deref() == Some("Buffer") {
                let data =
                    data.ok_or_else(|| PyErr::new::<pyo3::exceptions::PyValueError, _>("Buffer tag requires data"))?;
                let values = data.cast::<PyList>().map_err(|_| {
                    PyErr::new::<pyo3::exceptions::PyValueError, _>("Buffer data must be a list of bytes")
                })?;
                let mut bytes = Vec::with_capacity(values.len());
                for value in values.iter() {
                    if value.cast::<PyBool>().is_ok() {
                        return Err(PyErr::new::<pyo3::exceptions::PyValueError, _>(
                            "Buffer byte must be an integer from 0 to 255",
                        ));
                    }
                    bytes.push(value.extract::<u8>().map_err(|_| {
                        PyErr::new::<pyo3::exceptions::PyValueError, _>("Buffer byte must be an integer from 0 to 255")
                    })?);
                }
                return Ok(serde_json::json!({"type":"Buffer", "data":bytes, "__enc__":true, "length":bytes.len()}));
            }
        }
        let mut json_map = Map::new();
        for (key, value) in dict.iter() {
            let key = key.extract::<String>()?;
            let value = py_object_to_json_value(&value)?;
            json_map.insert(key, value);
        }
        Ok(Value::Object(json_map))
    } else if let Ok(tuple) = obj.cast::<PyTuple>() {
        let mut json_list = Vec::new();
        for item in tuple.iter() {
            json_list.push(py_object_to_json_value(&item)?);
        }
        Ok(Value::Array(json_list))
    } else if let Ok(boolean) = obj.cast::<PyBool>() {
        Ok(Value::Bool(boolean.extract::<bool>()?))
    } else if let Ok(float) = obj.cast::<PyFloat>() {
        let num = float.extract::<f64>()?;
        if !num.is_finite() {
            // JSON has no NaN/Infinity: `restore_bridge_tags` makes it `Variant::NonFinite` again.
            return Ok(serde_json::json!({"$__el_type": "Number", "data": js_non_finite_text(num)}));
        }
        Ok(serde_json::json!(num))
    } else if let Ok(int) = obj.cast::<PyInt>() {
        let num = int.extract::<i64>()?;
        Ok(serde_json::json!(num))
    } else if let Ok(string) = obj.cast::<PyString>() {
        Ok(Value::String(string.extract::<String>()?))
    } else {
        Ok(Value::Null)
    }
}

/// Encode runtime values for the Python flow bridge while preserving binary identity.
pub fn variant_to_bridge_json(value: &Variant) -> Value {
    match value {
        Variant::Bytes(bytes) => serde_json::json!({"$__el_type":"Buffer", "data":bytes}),
        Variant::NonFinite(number) => serde_json::json!({"$__el_type":"Number", "data":js_non_finite_text(*number)}),
        Variant::Array(values) => Value::Array(values.iter().map(variant_to_bridge_json).collect()),
        Variant::Object(values) => {
            Value::Object(values.iter().map(|(key, value)| (key.clone(), variant_to_bridge_json(value))).collect())
        }
        _ => serde_json::to_value(value).unwrap_or(Value::Null),
    }
}

pub fn message_to_bridge_json(message: &Msg) -> Value {
    let mut value = variant_to_bridge_json(message.as_variant());
    if let (Some(link_stack), Some(object)) = (&message.link_call_stack, value.as_object_mut()) {
        object.insert("_linkSource".into(), serde_json::to_value(link_stack).unwrap_or(Value::Null));
    }
    value
}

pub fn json_value_to_py_object(py: Python, value: &Value) -> PyResult<Py<PyAny>> {
    match value {
        Value::Null => Ok(py.None()),
        Value::Bool(b) => Ok(b.into_pyobject(py)?.to_owned().into_any().unbind()),
        Value::Number(n) => {
            if let Some(int) = n.as_i64() {
                Ok(int.into_pyobject(py)?.into_any().unbind())
            } else if let Some(float) = n.as_f64() {
                Ok(PyFloat::new(py, float).into_any().unbind())
            } else {
                Err(PyErr::new::<pyo3::exceptions::PyValueError, _>("Invalid number type".to_string()))
            }
        }
        Value::String(s) => Ok(PyString::new(py, s).into_any().unbind()),
        Value::Array(arr) => {
            let list = PyList::empty(py);
            for item in arr {
                let py_item = json_value_to_py_object(py, item)?;
                list.append(py_item)?;
            }
            Ok(list.into_any().unbind())
        }
        Value::Object(obj) if obj.len() == 2 && obj.get("$__el_type").and_then(Value::as_str) == Some("Number") => {
            let number = match obj.get("data").and_then(Value::as_str) {
                Some("Infinity") => f64::INFINITY,
                Some("-Infinity") => f64::NEG_INFINITY,
                _ => f64::NAN,
            };
            Ok(PyFloat::new(py, number).into_any().unbind())
        }
        Value::Object(obj) => {
            let dict = PyDict::new(py);
            for (key, value) in obj {
                let py_key = PyString::new(py, key);
                let py_value = json_value_to_py_object(py, value)?;
                dict.set_item(py_key, py_value)?;
            }
            Ok(dict.into_any().unbind())
        }
    }
}
