# The languages keep their own names, so only the system needs a text.
language = Language
system = As the system

# $name: the first name of the person
greeting = Hello, { $name }!

photos = { $count ->
    [one] One photo
   *[other] { $count } photos
}

# $amount: an amount with its currency
cost = The trip cost { $amount }.

# $date: a day with its name
start = It starts on { $date }.
pick = Pick a day and finish the plan.
