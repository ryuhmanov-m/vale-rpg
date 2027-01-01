//! Условия: короткие строки вроде `met_elder`, `!angry`, `mastery.fire>=2`, `has:minecraft:bread`,
//! а также `fair_day` и `{"day_mod": [4, 3]}` / `day_mod:4=3`.
//! Список условий выполняется, когда верны все.
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Op {
    True,
    Ge,
    Le,
    Gt,
    Lt,
    Eq,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cond {
    not: bool,
    pub name: String,
    op: Op,
    value: f64,
}

impl Cond {
    pub fn parse(text: &str) -> Result<Cond, String> {
        let t = text.trim();
        let (not, t) = t.strip_prefix('!').map_or((false, t), |r| (true, r));
        if let Some(rest) = t.strip_prefix("day_mod:")
            && let Some((m, r)) = rest.split_once(',')
        {
            let modulus: u64 = m.trim().parse().map_err(|_| format!("в условии «{text}» нужен целый делитель > 0"))?;
            let rem: f64 = r.trim().parse().map_err(|_| format!("в условии «{text}» нужен остаток"))?;
            if modulus == 0 {
                return Err(format!("в условии «{text}» делитель должен быть > 0"));
            }
            return Ok(Cond { not, name: format!("day_mod:{modulus}"), op: Op::Eq, value: rem });
        }
        for (sign, op) in [(">=", Op::Ge), ("<=", Op::Le), (">", Op::Gt), ("<", Op::Lt), ("=", Op::Eq)] {
            if let Some((name, n)) = t.split_once(sign) {
                let value = n.trim().parse().map_err(|_| format!("в условии «{text}» справа нужно число"))?;
                return Ok(Cond { not, name: name.trim().into(), op, value });
            }
        }
        if t.is_empty() || t.contains(' ') {
            return Err(format!("непонятное условие «{text}»"));
        }
        Ok(Cond { not, name: t.into(), op: Op::True, value: 0.0 })
    }

    pub fn parse_value(v: &Value) -> Result<Cond, String> {
        if let Some(s) = v.as_str() {
            return Self::parse(s);
        }
        if let Some(obj) = v.as_object()
            && obj.len() == 1
            && let Some(arr) = obj.get("day_mod").and_then(Value::as_array)
            && arr.len() == 2
            && let (Some(m), Some(r)) = (arr[0].as_u64(), arr[1].as_u64())
            && m > 0
        {
            return Ok(Cond { not: false, name: format!("day_mod:{m}"), op: Op::Eq, value: r as f64 });
        }
        Err(format!("непонятное условие: {v}"))
    }

    pub fn test(&self, value: f64) -> bool {
        let yes = match self.op {
            Op::True => value > 0.0,
            Op::Ge => value >= self.value,
            Op::Le => value <= self.value,
            Op::Gt => value > self.value,
            Op::Lt => value < self.value,
            Op::Eq => (value - self.value).abs() < 1e-6,
        };
        yes != self.not
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_flags_numbers_and_negation() {
        assert!(Cond::parse("met").unwrap().test(1.0));
        assert!(Cond::parse("!met").unwrap().test(0.0));
        let c = Cond::parse("mastery.fire >= 2").unwrap();
        assert_eq!(c.name, "mastery.fire");
        assert!(c.test(2.0) && !c.test(1.9));
        assert!(Cond::parse("gold>много").is_err());
        assert!(Cond::parse("два слова").is_err());
    }

    #[test]
    fn reads_day_mod_formats() {
        let obj = Cond::parse_value(&json!({"day_mod": [4, 3]})).unwrap();
        assert_eq!(obj.name, "day_mod:4");
        assert!(obj.test(3.0) && !obj.test(2.0) && !obj.test(0.0));
        let s1 = Cond::parse("day_mod:4=3").unwrap();
        let s2 = Cond::parse("day_mod:4,3").unwrap();
        assert_eq!(obj, s1);
        assert_eq!(obj, s2);
        assert!(Cond::parse_value(&json!({"day_mod": [0, 0]})).is_err());
    }
}
