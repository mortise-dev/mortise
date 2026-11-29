<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        Schema::create('carts', fn ($table) => $table->id());
        Schema::table('orders', fn ($table) => $table->foreignId('cart_id'));
    }
};
