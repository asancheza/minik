use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::ffi::OsString;

pub fn serialize<S: Serializer>(
    vars: &[(OsString, OsString)],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    use serde::ser::Error;
    let text: Result<Vec<(&str, &str)>, S::Error> = vars
        .iter()
        .map(|(key, value)| {
            let key = key
                .to_str()
                .ok_or_else(|| S::Error::custom("native environment key is not UTF-8"))?;
            let value = value
                .to_str()
                .ok_or_else(|| S::Error::custom("native environment value is not UTF-8"))?;
            Ok((key, value))
        })
        .collect();
    text?.serialize(serializer)
}

pub fn deserialize<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<(OsString, OsString)>, D::Error> {
    Vec::<(String, String)>::deserialize(deserializer).map(|vars| {
        vars.into_iter()
            .map(|(key, value)| (key.into(), value.into()))
            .collect()
    })
}
