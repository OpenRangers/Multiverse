//! Одна и та же на всех системах математика боя: синус, косинус, тангенс, арксинус, арккосинус, арктангенс и гипотенуза —
//! из `libm` (порт математики musl на Rust), а не из системной библиотеки. Бой считают и сервер, и клиенты, а `f64::sin` и подобные зовут математику системы: у сервера под Linux последние знаки расходились
//! с клиентами под Windows, хэш сходился 8 раз из 25. Корень, `floor`, `abs` и арифметика точны по
//! IEEE 754 — их можно брать из `std`; системные функции в крейте запрещает `clippy.toml`.

/// Методы с приставкой `d` вместо `sin`, `cos`, … `std`: тот же смысл, тот же порядок аргументов.
pub trait DetMath: Sized {
    fn dsin(self) -> Self;
    fn dcos(self) -> Self;
    fn dtan(self) -> Self;
    fn dasin(self) -> Self;
    fn dacos(self) -> Self;
    /// `self.datan2(x)` — как `self.atan2(x)`: угол точки `(x, self)`.
    fn datan2(self, x: Self) -> Self;
    fn dhypot(self, y: Self) -> Self;
    fn dsin_cos(self) -> (Self, Self);
}

impl DetMath for f64 {
    fn dsin(self) -> f64 {
        libm::sin(self)
    }
    fn dcos(self) -> f64 {
        libm::cos(self)
    }
    fn dtan(self) -> f64 {
        libm::tan(self)
    }
    fn dasin(self) -> f64 {
        libm::asin(self)
    }
    fn dacos(self) -> f64 {
        libm::acos(self)
    }
    fn datan2(self, x: f64) -> f64 {
        libm::atan2(self, x)
    }
    fn dhypot(self, y: f64) -> f64 {
        libm::hypot(self, y)
    }
    fn dsin_cos(self) -> (f64, f64) {
        libm::sincos(self)
    }
}

impl DetMath for f32 {
    fn dsin(self) -> f32 {
        libm::sinf(self)
    }
    fn dcos(self) -> f32 {
        libm::cosf(self)
    }
    fn dtan(self) -> f32 {
        libm::tanf(self)
    }
    fn dasin(self) -> f32 {
        libm::asinf(self)
    }
    fn dacos(self) -> f32 {
        libm::acosf(self)
    }
    fn datan2(self, x: f32) -> f32 {
        libm::atan2f(self, x)
    }
    fn dhypot(self, y: f32) -> f32 {
        libm::hypotf(self, y)
    }
    fn dsin_cos(self) -> (f32, f32) {
        libm::sincosf(self)
    }
}
