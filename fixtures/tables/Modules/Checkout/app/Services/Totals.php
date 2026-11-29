<?php

namespace Modules\Checkout\Services;

use Illuminate\Support\Facades\DB;

class Totals
{
    public function due(int $customer): float
    {
        return DB::table('invoices')
            ->join('payments', 'payments.invoice_id', '=', 'invoices.id')
            ->leftJoin('orders as o', 'o.id', '=', 'invoices.order_id')
            ->where('invoices.customer_id', $customer)
            ->sum('invoices.total');
    }

    public function paid(): float
    {
        return DB::query()->from('invoices')->sum('paid');
    }
}
