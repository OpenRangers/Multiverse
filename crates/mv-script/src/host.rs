use crate::value::Value;

/// Хост скрипта — мир с игроком контекста.
pub trait ScriptHost {
    fn library_call(&mut self, signature: &str, _args: &[Value]) -> Result<Value, String> {
        Err(format!("Failed to load function {signature}"))
    }
    fn library_import(&self, lib: &str, _name: Option<&str>) -> Result<Vec<crate::Var>, String> {
        Err(format!("Failed to load library {lib}"))
    }
    /// Виды временных результатов операторов в порядке дерева кода. Без ключа — код дня.
    fn operator_kinds(
        &mut self,
        _key: Option<usize>,
        _code: &[crate::lang::Stmt],
    ) -> Option<&mut Vec<u8>> {
        None
    }
    /// Переменные кода с ключом `key`: состояния, диалога, кода действия. Код уже
    /// идёт — переменные идущего ([`Self::park_vars`]).
    fn load_vars(&mut self, _key: usize) -> Vec<crate::Var> {
        Vec::new()
    }
    /// Вернуть их после запуска — туда, откуда взяты.
    fn store_vars(&mut self, _key: usize, _vars: Vec<crate::Var>) {}
    /// Код с ключом `key` зовёт мир, а тот может войти в этот же код: на время вызова переменные лежат у хоста. Негде — хост отдаёт их назад.
    fn park_vars(&mut self, _key: usize, vars: Vec<crate::Var>) -> Result<(), Vec<crate::Var>> {
        Err(vars)
    }
    /// Забрать отданное последним [`Self::park_vars`] — с правками вложенных запусков.
    fn unpark_vars(&mut self) -> Vec<crate::Var> {
        Vec::new()
    }

    /// `Rnd(a, b)` — одна тяга `I[a, b]` генератора галактики хоста.
    fn rnd(&mut self, a: i32, b: i32) -> i32;

    /// Поток строчной rnd. Отдельный от галактического Rnd.
    fn system_seed(&mut self) -> &mut u32;

    /// `ChangeState(n)` — смена состояния корабля `ship`. Код входа и дня нового состояния исполняет
    /// исполнитель скрипта (следующая задача); хост записывает состояние кораблю.
    fn change_state(&mut self, ship: u32, state: i32);

    /// Перед записью мир проверяет существование корабля и имени состояния.
    fn try_change_state(&mut self, ship: u32, target: &Value) -> Result<(), String> {
        let state = match target {
            Value::Str(name) => self.state_number(name),
            _ => target.as_i64() as i32,
        };
        self.change_state(ship, state);
        Ok(())
    }

    /// Номер состояния по имени в текущем скрипте.
    fn state_number(&self, _name: &str) -> i32 {
        0
    }

    /// Прочие функции API: `None` — функции нет.
    fn call(&mut self, name: &str, args: &[Value]) -> Option<Value>;

    /// То же с переменными блока (общими и локальными скрипта): хост может на время вызова отдать их миру — коду,
    /// который вызов исполнит вложенно. По умолчанию — [`Self::call`].
    fn call_vars(
        &mut self,
        name: &str,
        args: &[Value],
        _globals: &mut Vec<crate::value::Var>,
        _locals: &mut Vec<crate::value::Var>,
    ) -> Option<Value> {
        self.call(name, args)
    }

    /// Ошибка известной функции прерывает исполняемый код, а не подменяет результат нулём.
    fn try_call_vars(
        &mut self,
        name: &str,
        args: &[Value],
        globals: &mut Vec<crate::value::Var>,
        locals: &mut Vec<crate::value::Var>,
    ) -> Result<Option<Value>, String> {
        Ok(self.call_vars(name, args, globals, locals))
    }

    /// Код, который вызов хоста велел исполнить сразу, по месту: пары «значение `CurShip`, код»; пустое значение — `CurShip`, текущий корабль и `EndState`
    /// остаются вызвавшего кода. Исполнитель забирает их после каждого вызова.
    fn nested(&mut self) -> Vec<(Value, Vec<crate::lang::Stmt>)> {
        Vec::new()
    }

    /// Текущий корабль скрипта на время вложенного кода ([`Self::nested`]) — тот же, что в `CurShip`: по нему `GetData`,
    /// `SetData` и `Hit` без корабля находят привязку. Итог — прежний, его исполнитель вернёт.
    fn switch_ship(&mut self, _ship: &Value) -> Value {
        Value::Empty
    }

    /// Выходные аргументы последнего вызова: пары «номер аргумента, новое значение»; аргумент-переменная получает значение. Исполнитель
    /// забирает их после каждого вызова.
    fn out_args(&mut self) -> Vec<(usize, Value)> {
        Vec::new()
    }

    /// Имена переменных, переданных аргументами следующему вызову `RunFunctionFromScript` (не переменная — пусто): их
    /// видит `ArrayAdd` без имени у параметра `ref`.
    fn arg_names(&mut self, _names: Vec<String>) {}

    /// Встроенная константа (имя, которого нет среди переменных: `t_UselessItem` …); `None` — нет такой.
    fn constant(&mut self, _name: &str) -> Option<Value> {
        None
    }
}

/// Заглушка: `Rnd` — свой простой счётчик, состояние и прочие вызовы пишутся в журнал (`log`), результат — пусто.
#[derive(Clone, Debug, Default)]
pub struct StubHost {
    pub log: Vec<String>,
    pub seed: u32,
    pub system_seed: u32,
}

impl ScriptHost for StubHost {
    fn system_seed(&mut self) -> &mut u32 {
        &mut self.system_seed
    }

    fn rnd(&mut self, a: i32, b: i32) -> i32 {
        self.seed = self.seed.wrapping_mul(134_775_813).wrapping_add(1);
        let span = (i64::from(b) - i64::from(a) + 1).max(1);
        (i64::from(a) + i64::from(self.seed) % span) as i32
    }

    fn change_state(&mut self, ship: u32, state: i32) {
        self.log
            .push(format!("ЗАГЛУШКА ChangeState({ship}, {state})"));
    }

    fn call(&mut self, name: &str, args: &[Value]) -> Option<Value> {
        self.log
            .push(format!("ЗАГЛУШКА {name}({} арг.)", args.len()));
        Some(Value::Empty)
    }
}
