//! Generates the login and sync SQL for a point-and-click [`QueryBuilder`]
//! selection.
//!
//! Identifiers are always bracket-quoted, filter values are emitted as literals
//! validated against the column type, and the caller's credentials stay
//! `@account` / `@password` placeholders that the MSSQL provider binds. The
//! client-supplied `data_type` only picks a [`TypeClass`]; it is never emitted.

use time::{Date, Month, Time};

use crate::domain::{ColumnRef, FilterOp, QueryBuilder, QueryFilter};

const MAX_IDENTIFIER_CHARS: usize = 128;
const MAX_FILTERS: usize = 20;
const MAX_LIST_VALUES: usize = 200;
const MAX_VALUE_CHARS: usize = 1000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedQueries {
    pub query: String,
    pub list_query: String,
    pub key_col: String,
    pub display_col: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TypeClass {
    Text { padded: bool },
    Integer,
    Exact,
    Approximate,
    Boolean,
    Date,
    DateTime,
    Time,
    Guid,
}

fn classify(data_type: &str) -> Option<TypeClass> {
    Some(match data_type.to_ascii_lowercase().as_str() {
        "varchar" | "nvarchar" => TypeClass::Text { padded: false },
        "char" | "nchar" => TypeClass::Text { padded: true },
        "tinyint" | "smallint" | "int" | "bigint" => TypeClass::Integer,
        "decimal" | "numeric" => TypeClass::Exact,
        "money" | "smallmoney" | "float" | "real" => TypeClass::Approximate,
        "bit" => TypeClass::Boolean,
        "date" => TypeClass::Date,
        "datetime" | "datetime2" | "smalldatetime" | "datetimeoffset" => TypeClass::DateTime,
        "time" => TypeClass::Time,
        "uniqueidentifier" => TypeClass::Guid,
        _ => return None,
    })
}

/// Whether a column of this type can be used in a filter.
pub fn is_filterable(data_type: &str) -> bool {
    classify(data_type).is_some()
}

/// Whether a column of this type can be the account, password, key, or display
/// column. Types whose text form is lossy or locale-dependent are excluded:
/// two different keys could otherwise collapse into the same user.
pub fn is_identity(data_type: &str) -> bool {
    matches!(
        classify(data_type),
        Some(TypeClass::Text { .. } | TypeClass::Integer | TypeClass::Exact | TypeClass::Guid)
    )
}

pub fn generate(qb: &QueryBuilder) -> Result<GeneratedQueries, String> {
    let schema = quote_identifier(&qb.schema)?;
    let table = quote_identifier(&qb.table)?;
    for column in [&qb.account, &qb.password, &qb.key, &qb.display] {
        if !is_identity(&column.data_type) {
            return Err(format!(
                "column {} has type {}, which cannot be used here",
                column.name, column.data_type
            ));
        }
    }
    if qb.filters.len() > MAX_FILTERS {
        return Err(format!("at most {MAX_FILTERS} filters are allowed"));
    }

    let mut select = output_expression(&qb.key)?;
    // Selecting one column twice would make the by-name lookup ambiguous.
    if qb.display.name != qb.key.name {
        select = format!("{select}, {}", output_expression(&qb.display)?);
    }
    let from = format!("SELECT {select}\nFROM {schema}.{table}");

    let filters = qb
        .filters
        .iter()
        .map(filter_condition)
        .collect::<Result<Vec<_>, _>>()?;
    let mut login = vec![
        account_condition(&qb.account)?,
        password_condition(&qb.password, qb.password_case_sensitive)?,
    ];
    login.extend(filters.iter().cloned());

    Ok(GeneratedQueries {
        query: format!("{from}{}", where_clause(&login)),
        list_query: format!("{from}{}", where_clause(&filters)),
        key_col: qb.key.name.clone(),
        display_col: qb.display.name.clone(),
    })
}

fn where_clause(conditions: &[String]) -> String {
    if conditions.is_empty() {
        String::new()
    } else {
        format!("\nWHERE {}", conditions.join("\n  AND "))
    }
}

/// The provider substitutes placeholders with a plain text replace, so one
/// inside a name or literal would be rewritten too.
fn reject_placeholder(text: &str) -> Result<(), String> {
    if text.contains("@account") || text.contains("@password") {
        return Err("names and values must not contain @account or @password".to_string());
    }
    Ok(())
}

fn quote_identifier(name: &str) -> Result<String, String> {
    if name.is_empty() || name.chars().count() > MAX_IDENTIFIER_CHARS || name.contains('\0') {
        return Err("table and column names must be 1 to 128 characters".to_string());
    }
    reject_placeholder(name)?;
    Ok(format!("[{}]", name.replace(']', "]]")))
}

fn output_expression(column: &ColumnRef) -> Result<String, String> {
    let name = quote_identifier(&column.name)?;
    Ok(match classify(&column.data_type) {
        Some(TypeClass::Text { padded: true }) => format!("RTRIM({name}) AS {name}"),
        Some(TypeClass::Text { padded: false } | TypeClass::Integer) => name,
        // The provider cannot read these types directly.
        _ => format!("CONVERT(nvarchar(100), {name}) AS {name}"),
    })
}

fn account_condition(column: &ColumnRef) -> Result<String, String> {
    let name = quote_identifier(&column.name)?;
    Ok(match classify(&column.data_type) {
        Some(TypeClass::Text { .. }) => format!("{name} = @account"),
        // Compare as text: converting the submitted account to the column type
        // would turn a mistyped account into a query error.
        _ => format!("CONVERT(nvarchar(100), {name}) = @account"),
    })
}

fn password_condition(column: &ColumnRef, case_sensitive: bool) -> Result<String, String> {
    let name = quote_identifier(&column.name)?;
    Ok(match classify(&column.data_type) {
        Some(TypeClass::Text { .. }) if case_sensitive => {
            format!("CONVERT(nvarchar(4000), {name}) COLLATE Latin1_General_BIN2 = @password")
        }
        Some(TypeClass::Text { .. }) => format!("{name} = @password"),
        _ => format!("CONVERT(nvarchar(100), {name}) = @password"),
    })
}

fn filter_condition(filter: &QueryFilter) -> Result<String, String> {
    let column = &filter.column;
    let name = quote_identifier(&column.name)?;
    let class = classify(&column.data_type).ok_or_else(|| {
        format!(
            "column {} has type {}, which cannot be filtered",
            column.name, column.data_type
        )
    })?;
    if !operator_applies(filter.op, class) {
        return Err(format!(
            "this operator cannot be used with column {}",
            column.name
        ));
    }

    let value_count_ok = match filter.op {
        FilterOp::IsNull | FilterOp::IsNotNull => filter.values.is_empty(),
        FilterOp::In => (1..=MAX_LIST_VALUES).contains(&filter.values.len()),
        _ => filter.values.len() == 1,
    };
    if !value_count_ok {
        return Err(format!("wrong number of values for column {}", column.name));
    }

    let single = |symbol: &str| -> Result<String, String> {
        let value = literal(class, &filter.values[0], &column.name)?;
        Ok(format!("{name} {symbol} {value}"))
    };
    match filter.op {
        FilterOp::Eq => single("="),
        FilterOp::Ne => single("<>"),
        FilterOp::Gt => single(">"),
        FilterOp::Gte => single(">="),
        FilterOp::Lt => single("<"),
        FilterOp::Lte => single("<="),
        FilterOp::Contains => {
            let pattern = like_pattern(&filter.values[0], &column.name)?;
            Ok(format!("{name} LIKE N'%{pattern}%'"))
        }
        FilterOp::StartsWith => {
            let pattern = like_pattern(&filter.values[0], &column.name)?;
            Ok(format!("{name} LIKE N'{pattern}%'"))
        }
        FilterOp::In => {
            let values = filter
                .values
                .iter()
                .map(|v| literal(class, v, &column.name))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(format!("{name} IN ({})", values.join(", ")))
        }
        FilterOp::IsNull => Ok(format!("{name} IS NULL")),
        FilterOp::IsNotNull => Ok(format!("{name} IS NOT NULL")),
    }
}

fn operator_applies(op: FilterOp, class: TypeClass) -> bool {
    match op {
        FilterOp::Eq | FilterOp::Ne | FilterOp::IsNull | FilterOp::IsNotNull => true,
        FilterOp::In => class != TypeClass::Boolean,
        FilterOp::Gt | FilterOp::Gte | FilterOp::Lt | FilterOp::Lte => {
            !matches!(class, TypeClass::Boolean | TypeClass::Guid)
        }
        FilterOp::Contains | FilterOp::StartsWith => matches!(class, TypeClass::Text { .. }),
    }
}

fn escape_text(value: &str, column: &str) -> Result<String, String> {
    if value.chars().count() > MAX_VALUE_CHARS || value.contains('\0') {
        return Err(format!("the value for column {column} is not valid text"));
    }
    reject_placeholder(value)?;
    Ok(value.replace('\'', "''"))
}

fn like_pattern(value: &str, column: &str) -> Result<String, String> {
    if value.is_empty() {
        return Err(format!("the value for column {column} must not be empty"));
    }
    let escaped = escape_text(value, column)?;
    Ok(escaped
        .replace('[', "[[]")
        .replace('%', "[%]")
        .replace('_', "[_]"))
}

fn literal(class: TypeClass, value: &str, column: &str) -> Result<String, String> {
    if let TypeClass::Text { .. } = class {
        return Ok(format!("N'{}'", escape_text(value, column)?));
    }
    let value = value.trim();
    match class {
        TypeClass::Text { .. } => None,
        TypeClass::Integer => value.parse::<i64>().ok().map(|n| n.to_string()),
        TypeClass::Exact | TypeClass::Approximate => decimal_literal(value),
        TypeClass::Boolean => match value.to_ascii_lowercase().as_str() {
            "1" | "true" => Some("1".to_string()),
            "0" | "false" => Some("0".to_string()),
            _ => None,
        },
        TypeClass::Date => parse_date(value).map(|d| format!("'{}'", compact_date(d))),
        TypeClass::DateTime => datetime_literal(value),
        TypeClass::Time => parse_time(value).map(|t| format!("'{}'", clock(t))),
        TypeClass::Guid => uuid::Uuid::parse_str(value)
            .ok()
            .map(|id| format!("'{}'", id.hyphenated())),
    }
    .ok_or_else(|| format!("the value for column {column} does not match its type"))
}

fn decimal_literal(value: &str) -> Option<String> {
    let unsigned = value.strip_prefix('-').unwrap_or(value);
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, "0"));
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    // 38 is the widest precision MSSQL accepts.
    (digits(whole) && digits(fraction) && whole.len() + fraction.len() <= 38)
        .then(|| value.to_string())
}

fn parse_date(value: &str) -> Option<Date> {
    let mut parts = value.split('-');
    let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || y.len() != 4 {
        return None;
    }
    let month = Month::try_from(m.parse::<u8>().ok()?).ok()?;
    let year = y.parse::<u16>().ok()?;
    Date::from_calendar_date(i32::from(year), month, d.parse().ok()?).ok()
}

fn parse_time(value: &str) -> Option<Time> {
    let mut parts = value.split(':');
    let (h, m) = (parts.next()?, parts.next()?);
    let s = parts.next().unwrap_or("0");
    if parts.next().is_some() {
        return None;
    }
    Time::from_hms(h.parse().ok()?, m.parse().ok()?, s.parse().ok()?).ok()
}

fn datetime_literal(value: &str) -> Option<String> {
    let Some((date, time)) = value.split_once(['T', ' ']) else {
        return parse_date(value).map(|d| format!("'{}'", compact_date(d)));
    };
    let (date, time) = (parse_date(date)?, parse_time(time)?);
    Some(format!("'{} {}'", compact_date(date), clock(time)))
}

/// `YYYYMMDD` is the only date form legacy `datetime` columns read the same way
/// under every server language setting.
fn compact_date(d: Date) -> String {
    format!("{:04}{:02}{:02}", d.year(), u8::from(d.month()), d.day())
}

fn clock(t: Time) -> String {
    format!("{:02}:{:02}:{:02}", t.hour(), t.minute(), t.second())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(name: &str, data_type: &str) -> ColumnRef {
        ColumnRef {
            name: name.to_string(),
            data_type: data_type.to_string(),
        }
    }

    fn filter(column: ColumnRef, op: FilterOp, values: &[&str]) -> QueryFilter {
        QueryFilter {
            column,
            op,
            values: values.iter().map(|v| v.to_string()).collect(),
        }
    }

    fn builder(filters: Vec<QueryFilter>) -> QueryBuilder {
        QueryBuilder {
            schema: "dbo".to_string(),
            table: "STAFF".to_string(),
            account: col("ACCT", "varchar"),
            password: col("PWD", "varchar"),
            key: col("EMP_NO", "char"),
            display: col("NAME", "nvarchar"),
            password_case_sensitive: true,
            filters,
        }
    }

    fn condition(column: ColumnRef, op: FilterOp, values: &[&str]) -> Result<String, String> {
        filter_condition(&filter(column, op, values))
    }

    #[test]
    fn generates_both_queries() {
        let out = generate(&builder(vec![filter(
            col("STATUS", "int"),
            FilterOp::Eq,
            &["1"],
        )]))
        .unwrap();
        assert_eq!(
            out.query,
            "SELECT RTRIM([EMP_NO]) AS [EMP_NO], [NAME]\n\
             FROM [dbo].[STAFF]\n\
             WHERE [ACCT] = @account\n  \
             AND CONVERT(nvarchar(4000), [PWD]) COLLATE Latin1_General_BIN2 = @password\n  \
             AND [STATUS] = 1"
        );
        assert_eq!(
            out.list_query,
            "SELECT RTRIM([EMP_NO]) AS [EMP_NO], [NAME]\nFROM [dbo].[STAFF]\nWHERE [STATUS] = 1"
        );
        assert_eq!(
            (out.key_col.as_str(), out.display_col.as_str()),
            ("EMP_NO", "NAME")
        );
    }

    #[test]
    fn list_query_has_no_where_without_filters() {
        let out = generate(&builder(vec![])).unwrap();
        assert!(!out.list_query.contains("WHERE"));
    }

    #[test]
    fn same_key_and_display_column_is_selected_once() {
        let mut qb = builder(vec![]);
        qb.display = qb.key.clone();
        assert!(
            generate(&qb)
                .unwrap()
                .query
                .starts_with("SELECT RTRIM([EMP_NO]) AS [EMP_NO]\n")
        );
    }

    #[test]
    fn password_case_sensitivity_can_be_disabled() {
        let mut qb = builder(vec![]);
        qb.password_case_sensitive = false;
        assert!(generate(&qb).unwrap().query.contains("[PWD] = @password"));
    }

    #[test]
    fn non_text_identity_columns_are_converted() {
        let mut qb = builder(vec![]);
        qb.account = col("ID", "int");
        qb.key = col("GUID", "uniqueidentifier");
        let query = generate(&qb).unwrap().query;
        assert!(query.contains("CONVERT(nvarchar(100), [ID]) = @account"));
        assert!(query.contains("CONVERT(nvarchar(100), [GUID]) AS [GUID]"));
    }

    #[test]
    fn unusable_types_are_rejected() {
        for data_type in ["image", "float", "datetime", "bit", "nonsense"] {
            let mut qb = builder(vec![]);
            qb.key = col("K", data_type);
            assert!(generate(&qb).is_err(), "{data_type} must not be a key");
        }
        assert!(condition(col("C", "xml"), FilterOp::IsNull, &[]).is_err());
    }

    #[test]
    fn names_and_values_are_escaped() {
        assert_eq!(
            condition(col("a]b", "nvarchar"), FilterOp::Eq, &["O'Brien"]).unwrap(),
            "[a]]b] = N'O''Brien'"
        );
        assert_eq!(
            condition(col("C", "varchar"), FilterOp::Contains, &["5%_[x]'"]).unwrap(),
            "[C] LIKE N'%5[%][_][[]x]''%'"
        );
        assert_eq!(
            condition(col("C", "varchar"), FilterOp::StartsWith, &["A"]).unwrap(),
            "[C] LIKE N'A%'"
        );
    }

    #[test]
    fn placeholders_in_names_and_values_are_rejected() {
        assert!(condition(col("C", "varchar"), FilterOp::Eq, &["x@account"]).is_err());
        assert!(condition(col("@password", "varchar"), FilterOp::IsNull, &[]).is_err());
        let mut qb = builder(vec![]);
        qb.table = "t@account".to_string();
        assert!(generate(&qb).is_err());
    }

    #[test]
    fn typed_literals_are_validated() {
        let ok = |t: &str, v: &str| condition(col("C", t), FilterOp::Eq, &[v]);
        assert_eq!(ok("int", " 7 ").unwrap(), "[C] = 7");
        assert_eq!(ok("decimal", "-1.50").unwrap(), "[C] = -1.50");
        assert_eq!(ok("bit", "true").unwrap(), "[C] = 1");
        assert_eq!(ok("date", "2026-01-31").unwrap(), "[C] = '20260131'");
        assert_eq!(
            ok("datetime", "2026-01-31T08:30").unwrap(),
            "[C] = '20260131 08:30:00'"
        );
        assert_eq!(ok("time", "08:30").unwrap(), "[C] = '08:30:00'");
        for (data_type, value) in [
            ("int", "1 OR 1=1"),
            ("int", ""),
            ("decimal", "1e5"),
            ("decimal", "1."),
            ("float", "NaN"),
            ("bit", "2"),
            ("date", "2026-02-30"),
            ("date", "01/02/2026"),
            ("datetime", "2026-01-31' OR 1=1"),
            ("uniqueidentifier", "abc"),
        ] {
            assert!(ok(data_type, value).is_err(), "{data_type} {value:?}");
        }
    }

    #[test]
    fn value_counts_and_operators_are_checked() {
        let status = || col("S", "varchar");
        assert_eq!(
            condition(status(), FilterOp::In, &["A", "B"]).unwrap(),
            "[S] IN (N'A', N'B')"
        );
        assert_eq!(
            condition(status(), FilterOp::IsNull, &[]).unwrap(),
            "[S] IS NULL"
        );
        assert!(condition(status(), FilterOp::In, &[]).is_err());
        assert!(condition(status(), FilterOp::Eq, &[]).is_err());
        assert!(condition(status(), FilterOp::IsNull, &["x"]).is_err());
        assert!(condition(status(), FilterOp::Contains, &[""]).is_err());
        assert!(condition(col("S", "int"), FilterOp::Contains, &["1"]).is_err());
        assert!(condition(col("S", "bit"), FilterOp::Gt, &["1"]).is_err());
    }
}
