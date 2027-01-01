//! Повороты: кватернионы и то немногое из векторов, что нужно вещам.
pub type V3 = [f32; 3];

pub fn add(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] + b[i])
}

pub fn mul(a: V3, k: f32) -> V3 {
    a.map(|x| x * k)
}

pub fn mix(a: V3, b: V3, k: f32) -> V3 {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k)
}

pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub fn unit(a: V3) -> V3 {
    let n = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    if n < 1e-6 { [0.0, 1.0, 0.0] } else { mul(a, 1.0 / n) }
}

/// Поворот: x, y, z, w.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat([f32; 4]);

impl Quat {
    pub const ONE: Quat = Quat([0.0, 0.0, 0.0, 1.0]);

    pub fn about(axis: V3, degrees: f32) -> Quat {
        let (s, c) = (degrees.to_radians() / 2.0).sin_cos();
        let a = mul(unit(axis), s);
        Quat([a[0], a[1], a[2], c])
    }

    /// Поворот, который ставит оси вещи `from` на оси мира `to`; обе тройки правые и единичные.
    pub fn between(from: [V3; 3], to: [V3; 3]) -> Quat {
        let m: [[f32; 3]; 3] = std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| to[k][r] * from[k][c]).sum()));
        let trace = m[0][0] + m[1][1] + m[2][2];
        let q = if trace > 0.0 {
            let s = (trace + 1.0).sqrt() * 2.0;
            [(m[2][1] - m[1][2]) / s, (m[0][2] - m[2][0]) / s, (m[1][0] - m[0][1]) / s, s / 4.0]
        } else {
            let i = (0..3).max_by(|a, b| m[*a][*a].total_cmp(&m[*b][*b])).unwrap_or(0);
            let (j, k) = ((i + 1) % 3, (i + 2) % 3);
            let s = (1.0 + m[i][i] - m[j][j] - m[k][k]).max(1e-9).sqrt() * 2.0;
            let mut q = [0.0; 4];
            q[i] = s / 4.0;
            q[j] = (m[j][i] + m[i][j]) / s;
            q[k] = (m[k][i] + m[i][k]) / s;
            q[3] = (m[k][j] - m[j][k]) / s;
            q
        };
        Quat(q).unit()
    }

    fn unit(self) -> Quat {
        let n = self.0.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
        Quat(self.0.map(|x| x / n))
    }

    /// Сначала `other`, потом этот.
    pub fn after(self, other: Quat) -> Quat {
        let ([ax, ay, az, aw], [bx, by, bz, bw]) = (self.0, other.0);
        Quat([
            aw * bx + ax * bw + ay * bz - az * by,
            aw * by - ax * bz + ay * bw + az * bx,
            aw * bz + ax * by - ay * bx + az * bw,
            aw * bw - ax * bx - ay * by - az * bz,
        ])
        .unit()
    }

    pub fn turn(self, v: V3) -> V3 {
        let [x, y, z, w] = self.0;
        let q = [x, y, z];
        let t = mul(cross(q, v), 2.0);
        add(add(v, mul(t, w)), cross(q, t))
    }

    /// Кратчайшим путём к другому повороту.
    pub fn toward(self, other: Quat, k: f32) -> Quat {
        let dot: f32 = (0..4).map(|i| self.0[i] * other.0[i]).sum();
        let (sign, dot) = (dot.signum(), dot.abs().min(1.0));
        let (a, b) = if dot > 0.9995 {
            (1.0 - k, k)
        } else {
            let t = dot.acos();
            (((1.0 - k) * t).sin() / t.sin(), (k * t).sin() / t.sin())
        };
        Quat(std::array::from_fn(|i| self.0[i] * a + other.0[i] * b * sign)).unit()
    }

    pub fn axis(self) -> (V3, f32) {
        let [x, y, z, w] = self.0;
        let s = (x * x + y * y + z * z).sqrt();
        if s < 1e-6 { ([0.0, 1.0, 0.0], 0.0) } else { ([x / s, y / s, z / s], (2.0 * s.atan2(w)).to_degrees()) }
    }

    /// Насколько вверх и вниз торчит повёрнутая коробка с такими полуразмерами.
    pub fn tall(self, axes: [V3; 3], half: V3) -> f32 {
        (0..3).map(|i| self.turn(axes[i])[1].abs() * half[i]).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: V3, b: V3) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-4)
    }

    #[test]
    fn turns_agree() {
        assert!(near(Quat::about([0.0, 1.0, 0.0], 90.0).turn([1.0, 0.0, 0.0]), [0.0, 0.0, -1.0]));
        let (x, y, z) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
        // Картинка лицом вверх, во всех четырёх четвертях.
        for deg in [0.0f32, 75.0, 180.0, 290.0] {
            let l = [deg.to_radians().cos(), 0.0, deg.to_radians().sin()];
            let q = Quat::between([x, y, z], [l, cross(y, l), y]);
            assert!(near(q.turn(z), y) && near(q.turn(x), l), "{deg}");
            let (axis, turn) = q.axis();
            assert!(near(Quat::about(axis, turn).turn(x), l));
        }
        let q = Quat::about(x, 80.0);
        assert!(near(Quat::ONE.toward(q, 0.5).turn(y), Quat::about(x, 40.0).turn(y)));
        assert!(near(q.after(Quat::about(z, 90.0)).turn(x), q.turn(y)));
        assert!((Quat::about(z, 90.0).tall([x, y, z], [0.5, 0.1, 0.0]) - 0.5).abs() < 1e-4);
    }
}
