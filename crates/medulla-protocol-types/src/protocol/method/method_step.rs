/// Passes one chunk's variants on to the next chunk and, under `contract-schema`, also declares
/// them as a schema mirror enum of their own. `Method`'s JSON Schema is the union of the mirrors':
/// one derived schema function over every variant needs a multi-megabyte frame at opt-level 0,
/// while one function per chunk fits the default test thread stack.
macro_rules! __eg_method_step {
    (next = $next:ident, mirror = $mirror:ident, acc = [$($acc:tt)*], own = [$($own:tt)*]) => {
        #[cfg(feature = "contract-schema")]
        #[doc(hidden)]
        #[derive(schemars::JsonSchema)]
        #[serde(tag = "method", content = "params", deny_unknown_fields)]
        pub enum $mirror {
            $($own)*
        }
        $next!(@acc [$($acc)* $($own)*]);
    };
}

pub(crate) use __eg_method_step;
