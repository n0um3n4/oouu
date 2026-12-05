use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::io;

use serde::{Deserialize, Serialize};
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
    meals: Vec<ChosenMeal>,
    used: Inventory,
    shopping: Inventory,
}

#[derive(Serialize)]
struct ChosenMeal {
    day: String,
    meal: String,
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
            meals.push(ChosenMeal {
                day: choices.day,
                meal: recipe.title,
            });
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

pub(crate) fn pantry_review(source: &[u8]) -> io::Result<crate::oouu::Review> {
    use crate::artifact::ArtifactId;
    use crate::household::{csv_rows, short_text};

    let choices = include_str!("../../../../examples/demos/meal-choices.json");
    let mut pantry = Vec::new();
    for (line, portion) in csv_rows::<Portion>(source)? {
        short_text(&portion.item, line)?;
        short_text(&portion.unit, line)?;
        pantry.push(portion);
    }
    let inputs = MealInputs {
        pantry,
        days: serde_json::from_str(choices)?,
    };
    let ReviewedMenu {
        meals,
        used,
        shopping,
    } = MealPlan::verify(inputs)?;
    let mut report = String::from("Pantry meal plan\n\n");
    let mut facts = BTreeMap::new();
    for meal in meals {
        let _ = writeln!(report, "{} · {}", meal.day, meal.meal);
        facts.insert(meal.day, meal.meal);
    }
    report.push_str("\nFrom the pantry\n");
    for ((item, unit), amount) in used.into_iter().filter(|(_, amount)| *amount > 0) {
        let _ = writeln!(report, "{item} · {amount} {unit}");
    }
    report.push_str("\nShopping list\n");
    for ((item, unit), amount) in shopping.into_iter().filter(|(_, amount)| *amount > 0) {
        let _ = writeln!(report, "{item} · {amount} {unit}");
        facts.insert(format!("Shopping · {item}, {unit}"), amount.to_string());
    }
    let _ = writeln!(
        report,
        "\nPantry SHA-256: {}\nMeal choices SHA-256: {}",
        ArtifactId::of(source),
        ArtifactId::of(choices.as_bytes())
    );
    Ok(crate::oouu::Review {
        text: report,
        facts,
        dates: Vec::new(),
    })
}

#[test]
fn turns_a_selected_pantry_into_a_list_and_checks_its_values() {
    let sample = include_bytes!("../../../../examples/pantry.fixture.csv");
    let crate::oouu::Review {
        text: report,
        facts,
        ..
    } = pantry_review(sample).unwrap();
    assert!(report.contains("From the pantry\n"));
    assert!(report.contains("Shopping list\n"));
    assert!(facts.contains_key("Monday"));
    assert!(pantry_review(b"item,unit,quantity\nRice,cup,0\n").is_err());
    assert!(pantry_review(b"item,unit,quantity\nRice,,2\n").is_err());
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
