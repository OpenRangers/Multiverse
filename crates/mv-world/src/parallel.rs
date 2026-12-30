//! Пул один на все комнаты. Число рабочих передаёт приложение. При обходе
//! коллекций результат всегда собираем в порядке исходного списка.
pub fn configure(n: Option<usize>) -> Result<usize, rayon::ThreadPoolBuildError> {
    let n = n.unwrap_or_else(|| std::thread::available_parallelism().map_or(1, usize::from));
    rayon::ThreadPoolBuilder::new()
        .num_threads(n)
        .stack_size(8 * 1024 * 1024)
        .thread_name(|i| format!("mv-world-{i}"))
        .build_global()?;
    Ok(rayon::current_num_threads())
}

/// Считаем только независимые результаты. IndexedParallelIterator сохраняет
/// номер входа, в том числе когда разные части заканчивают в другом порядке.
/// Малый список выгоднее посчитать на месте, без передачи в очередь пула.
pub(crate) fn ordered<T: Sync, U: Send>(
    items: &[T],
    grain: usize,
    f: impl Fn(&T) -> U + Sync + Send,
) -> Vec<U> {
    use rayon::prelude::*;
    if cfg!(feature = "rngtrace") || items.len() < 2 * grain || rayon::current_num_threads() == 1 {
        items.iter().map(f).collect()
    } else {
        items.par_iter().with_min_len(grain).map(f).collect()
    }
}
