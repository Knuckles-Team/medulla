//! `avg` over an exact decimal, rounded half to even (MEDULLA-INCREMENTAL-VIEWS-R009.4).
//!
//! DataFusion's own decimal `avg` truncates the quotient. An incremental view emits the exact
//! average rounded half to even, so a view read would differ from its defining `SELECT` by one
//! unit in the last place whenever the dropped digits are above one half. This wrapper keeps
//! every other input type on DataFusion's `avg` and answers decimals with the rounded value, so
//! the view and a full recompute emit the same digits.

use std::sync::Arc;

use arrow::array::{Array, ArrayRef, Decimal128Array, UInt64Array};
use arrow::datatypes::{DataType, FieldRef};
use datafusion::error::{DataFusionError, Result as DfResult};
use datafusion::functions_aggregate::average::avg_udaf;
use datafusion::logical_expr::function::{AccumulatorArgs, StateFieldsArgs};
use datafusion::logical_expr::{
    Accumulator, AggregateUDF, AggregateUDFImpl, GroupsAccumulator, Signature,
};
use datafusion::scalar::ScalarValue;

/// The `avg` aggregate that rounds decimal averages half to even.
pub(crate) fn half_even_avg_udaf() -> AggregateUDF {
    AggregateUDF::new_from_impl(HalfEvenAvg { inner: avg_udaf() })
}

#[derive(Debug, PartialEq, Eq, Hash)]
struct HalfEvenAvg {
    inner: Arc<AggregateUDF>,
}

fn is_decimal(args: &AccumulatorArgs) -> bool {
    args.exprs
        .first()
        .and_then(|expr| expr.data_type(args.schema).ok())
        .is_some_and(|ty| matches!(ty, DataType::Decimal128(_, _)))
}

impl AggregateUDFImpl for HalfEvenAvg {
    fn name(&self) -> &str {
        self.inner.name()
    }
    fn aliases(&self) -> &[String] {
        self.inner.aliases()
    }
    fn signature(&self) -> &Signature {
        self.inner.signature()
    }
    fn return_type(&self, arg_types: &[DataType]) -> DfResult<DataType> {
        self.inner.return_type(arg_types)
    }
    fn state_fields(&self, args: StateFieldsArgs) -> DfResult<Vec<FieldRef>> {
        self.inner.state_fields(args)
    }
    fn coerce_types(&self, arg_types: &[DataType]) -> DfResult<Vec<DataType>> {
        self.inner.coerce_types(arg_types)
    }
    fn accumulator(&self, args: AccumulatorArgs) -> DfResult<Box<dyn Accumulator>> {
        if !is_decimal(&args) {
            return self.inner.accumulator(args);
        }
        let (in_precision, in_scale, out_type) = match (
            args.exprs[0].data_type(args.schema)?,
            args.return_field.data_type().clone(),
        ) {
            (DataType::Decimal128(precision, scale), out @ DataType::Decimal128(_, _)) => {
                (precision, scale, out)
            }
            _ => return self.inner.accumulator(args),
        };
        Ok(Box::new(HalfEvenDecimalAvg {
            sum: 0,
            count: 0,
            in_scale,
            out_type,
            // The state sum is declared with the input type, as DataFusion's own `avg` does.
            sum_type: DataType::Decimal128(in_precision, in_scale),
        }))
    }
    fn groups_accumulator_supported(&self, args: AccumulatorArgs) -> bool {
        // The grouped fast path of DataFusion truncates; decimals take the row accumulator.
        !is_decimal(&args) && self.inner.groups_accumulator_supported(args)
    }
    fn create_groups_accumulator(
        &self,
        args: AccumulatorArgs,
    ) -> DfResult<Box<dyn GroupsAccumulator>> {
        self.inner.create_groups_accumulator(args)
    }
}

/// Exact decimal sum and count; the quotient is rounded half to even at the result scale.
#[derive(Debug)]
struct HalfEvenDecimalAvg {
    sum: i128,
    count: u64,
    in_scale: i8,
    out_type: DataType,
    sum_type: DataType,
}

fn overflow() -> DataFusionError {
    DataFusionError::Execution("avg over a decimal overflowed its exact accumulator".into())
}

impl Accumulator for HalfEvenDecimalAvg {
    fn update_batch(&mut self, values: &[ArrayRef]) -> DfResult<()> {
        let array = values[0]
            .as_any()
            .downcast_ref::<Decimal128Array>()
            .ok_or_else(|| DataFusionError::Execution("avg expects a decimal column".into()))?;
        for value in array.iter().flatten() {
            self.sum = self.sum.checked_add(value).ok_or_else(overflow)?;
            self.count += 1;
        }
        Ok(())
    }

    fn evaluate(&mut self) -> DfResult<ScalarValue> {
        let DataType::Decimal128(precision, out_scale) = self.out_type else {
            return Err(DataFusionError::Internal(
                "avg result is not a decimal".into(),
            ));
        };
        if self.count == 0 {
            return Ok(ScalarValue::Decimal128(None, precision, out_scale));
        }
        let shift = u32::try_from(i32::from(out_scale) - i32::from(self.in_scale))
            .map_err(|_| overflow())?;
        let scaled = self
            .sum
            .checked_mul(10i128.checked_pow(shift).ok_or_else(overflow)?)
            .ok_or_else(overflow)?;
        let count = i128::from(self.count);
        let mut quotient = scaled / count;
        let twice_remainder = (scaled % count).unsigned_abs() * 2;
        let divisor = count.unsigned_abs();
        let away = if scaled < 0 { -1 } else { 1 };
        if twice_remainder > divisor || (twice_remainder == divisor && quotient % 2 != 0) {
            quotient += away;
        }
        Ok(ScalarValue::Decimal128(
            Some(quotient),
            precision,
            out_scale,
        ))
    }

    fn size(&self) -> usize {
        std::mem::size_of_val(self)
    }

    fn state(&mut self) -> DfResult<Vec<ScalarValue>> {
        let DataType::Decimal128(precision, scale) = self.sum_type else {
            return Err(DataFusionError::Internal(
                "avg state is not a decimal".into(),
            ));
        };
        Ok(vec![
            ScalarValue::UInt64(Some(self.count)),
            ScalarValue::Decimal128(Some(self.sum), precision, scale),
        ])
    }

    fn merge_batch(&mut self, states: &[ArrayRef]) -> DfResult<()> {
        let counts = states[0]
            .as_any()
            .downcast_ref::<UInt64Array>()
            .ok_or_else(|| DataFusionError::Execution("avg state count is invalid".into()))?;
        let sums = states[1]
            .as_any()
            .downcast_ref::<Decimal128Array>()
            .ok_or_else(|| DataFusionError::Execution("avg state sum is invalid".into()))?;
        for index in 0..counts.len() {
            if counts.is_null(index) || sums.is_null(index) {
                continue;
            }
            self.count += counts.value(index);
            self.sum = self
                .sum
                .checked_add(sums.value(index))
                .ok_or_else(overflow)?;
        }
        Ok(())
    }
}
