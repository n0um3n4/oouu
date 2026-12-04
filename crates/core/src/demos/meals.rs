use std::collections::{BTreeMap, BTreeSet};
use std::io;

use serde::Deserialize;
use serde_json::{Value, json};

use super::{Source, Task, invalid};

pub(super) struct MealPlan;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Portion {
    item: String,
    unit: String,
    quantity: u32,
}

type Inventory = BTreeMap<(String, String), u32>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipe {
    title: String,
    ingredients: Vec<Portion>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DayChoices {
    day: String,
    options: Vec<Recipe>,
}

pub(super) struct MealInputs {
    pantry: Vec<Portion>,
    days: Vec<DayChoices>,
}

pub(super) struct ReviewedMenu {
    meals: Vec<Value>,
    used: Inventory,
    shopping: Inventory,
}

impl Task for MealPlan {
    type Read<'input> = MealInputs;
    type Verified<'input> = ReviewedMenu;

    fn read<'a>(sources: &[Source<'a>]) -> io::Result<Self::Read<'a>> {
        let [pantry, choices] = sources else {
            return Err(invalid("meal plan needs a pantry and meal choices"));
        };
        Ok(MealInputs {
            pantry: serde_json::from_str(pantry.text)?,
            days: serde_json::from_str(choices.text)?,
        })
    }

    fn verify(input: Self::Read<'_>) -> io::Result<Self::Verified<'_>> {
        let mut stock = Inventory::new();
        for portion in input.pantry {
            add(&mut stock, portion.key()?, portion.quantity)?;
        }
        let mut used = Inventory::new();
        let mut shopping = Inventory::new();
        let mut meals = Vec::new();
        let mut days = BTreeSet::new();
        for choices in input.days {
            if !days.insert(choices.day.clone()) {
                return Err(invalid("meal plan has a repeated day"));
            }
            let mut scored = Vec::new();
            for recipe in choices.options {
                let mut items = BTreeSet::new();
                let mut missing = 0;
                for ingredients in &recipe.ingredients {
                    let key = ingredients.key()?;
                    if !items.insert(key.clone()) {
                        return Err(invalid("recipe repeats an ingredient and unit"));
                    }
                    if stock.get(&key).copied().unwrap_or_default() < ingredients.quantity {
                        missing += 1;
                    }
                }
                scored.push((missing, recipe));
            }
            let (_, recipe) = scored
                .into_iter()
                .min_by_key(|(missing, _)| *missing)
                .ok_or_else(|| invalid("day has no meal choices"))?;
            for ingredients in recipe.ingredients {
                let key = (ingredients.item, ingredients.unit);
                let available = stock.entry(key.clone()).or_default();
                let served = (*available).min(ingredients.quantity);
                *available -= served;
                add(&mut used, key.clone(), served)?;
                add(&mut shopping, key, ingredients.quantity - served)?;
            }
            meals.push(json!({"day": choices.day, "meal": recipe.title}));
        }
        Ok(ReviewedMenu {
            meals,
            used,
            shopping,
        })
    }

    fn present(menu: Self::Verified<'_>) -> Value {
        json!({"meals": menu.meals, "pantry_used": list(menu.used), "shopping_list": list(menu.shopping)})
    }
}

impl Portion {
    fn key(&self) -> io::Result<(String, String)> {
        if self.item.trim().is_empty() || self.unit.trim().is_empty() || self.quantity == 0 {
            return Err(invalid(
                "ingredients need a name, unit, and positive quantity",
            ));
        }
        Ok((self.item.clone(), self.unit.clone()))
    }
}

fn add(inventory: &mut Inventory, key: (String, String), amount: u32) -> io::Result<()> {
    let total = inventory.entry(key).or_default();
    *total = total
        .checked_add(amount)
        .ok_or_else(|| invalid("ingredient quantity overflow"))?;
    Ok(())
}

fn list(inventory: Inventory) -> Vec<Value> {
    inventory
        .into_iter()
        .filter(|(_, quantity)| *quantity > 0)
        .map(|((item, unit), quantity)| json!({"item": item, "unit": unit, "quantity": quantity}))
        .collect()
}
