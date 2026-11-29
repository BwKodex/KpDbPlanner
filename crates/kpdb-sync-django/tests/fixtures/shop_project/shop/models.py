from django.db import models


class Customer(models.Model):  # kpdb:client
    """A paying customer."""
    name = models.CharField(max_length=100)  # kpdb:client.name
    email = models.EmailField(null=True)

    class Meta:
        db_table = "customer"


class Order(models.Model):
    customer = models.ForeignKey(Customer, on_delete=models.CASCADE)
    placed = models.DateTimeField()
    total = models.DecimalField(max_digits=10, decimal_places=2)

    class Meta:
        indexes = [models.Index(fields=["placed"], name="order_placed")]
