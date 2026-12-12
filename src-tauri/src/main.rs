// Entry point для десктопной сборки.
// Вся логика лежит в lib.rs, чтобы её можно было переиспользовать в тестах.
// Релизный exe запускается как GUI-приложение: без консольного окна.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    altro_lib::run()
}
