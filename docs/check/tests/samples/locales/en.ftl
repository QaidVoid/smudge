# $name: the first name of the person
greeting = Hello, { $name }!

photos = { $count ->
    [one] One photo
   *[other] { $count } photos
}

taken = Taken on { $date }
price = Print it for { $amount }
ad = Ad
