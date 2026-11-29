<?php

namespace Modules\Checkout\Services;

use Illuminate\Support\Facades\DB;

class Report
{
    public function rows(string $name): array
    {
        // A name built at run time, raw SQL, a table of the app and a table of Checkout.
        return [
            DB::table($name)->get(),
            DB::table('invoice'.'s')->get(),
            DB::select('select * from invoices'),
            DB::table('users')->get(),
            DB::table('carts')->get(),
        ];
    }
}
